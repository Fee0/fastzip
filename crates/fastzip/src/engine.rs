use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};

use crate::sync::IgnorePoison;
use crate::{CancelToken, Error};

#[derive(Clone, Copy, Debug)]
pub(crate) struct QueueLimits {
    pub(crate) unit_count: usize,
    pub(crate) max_open_units: usize,
    pub(crate) max_running_follow_ups: usize,
}

pub(crate) struct WorkQueue<'c, F> {
    limits: QueueLimits,
    cancel: &'c CancelToken,
    state: Mutex<State<F>>,
    changed: Condvar,
}

struct State<F> {
    next_unit: usize,
    open_units: usize,
    running_jobs: usize,
    running_follow_ups: usize,
    follow_ups: VecDeque<F>,
    is_stopped: bool,
    failure: Option<Error>,
}

pub(crate) enum Job<F> {
    Unit(usize),
    FollowUp(F),
}

#[must_use]
pub(crate) struct RunningJob<'q, 'c, F> {
    queue: &'q WorkQueue<'c, F>,
    is_follow_up: bool,
}

impl<F> Drop for RunningJob<'_, '_, F> {
    fn drop(&mut self) {
        let mut state = self.queue.lock();
        state.running_jobs -= 1;
        if self.is_follow_up {
            state.running_follow_ups -= 1;
        }
        if std::thread::panicking() {
            state.is_stopped = true;
        }
        drop(state);
        self.queue.changed.notify_all();
    }
}

impl<'c, F> WorkQueue<'c, F> {
    pub(crate) fn new(limits: QueueLimits, cancel: &'c CancelToken) -> Self {
        Self {
            limits,
            cancel,
            state: Mutex::new(State {
                next_unit: 0,
                open_units: 0,
                running_jobs: 0,
                running_follow_ups: 0,
                follow_ups: VecDeque::new(),
                is_stopped: false,
                failure: None,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<F>> {
        self.state.lock().ignore_poison()
    }

    pub(crate) fn run_jobs(&self, mut run: impl FnMut(Job<F>) -> Result<(), Error>) {
        while let Some((job, _running)) = self.next_job() {
            if let Err(error) = run(job) {
                self.fail(error);
            }
        }
    }

    fn next_job(&self) -> Option<(Job<F>, RunningJob<'_, 'c, F>)> {
        let mut state = self.lock();
        loop {
            if self.cancel.is_cancelled() {
                state.fail(Error::Cancelled);
            }
            if state.is_stopped {
                return None;
            }
            let may_run_follow_up = state.running_follow_ups < self.limits.max_running_follow_ups;
            if may_run_follow_up && let Some(follow_up) = state.follow_ups.pop_front() {
                state.running_follow_ups += 1;
                return Some((Job::FollowUp(follow_up), self.running(&mut state, true)));
            }
            let has_units_left = state.next_unit < self.limits.unit_count;
            if has_units_left && state.open_units < self.limits.max_open_units {
                let unit = state.next_unit;
                state.next_unit += 1;
                state.open_units += 1;
                return Some((Job::Unit(unit), self.running(&mut state, false)));
            }
            if !has_units_left && state.running_jobs == 0 && state.follow_ups.is_empty() {
                return None;
            }
            let can_be_woken = state.running_jobs > 0 || !state.follow_ups.is_empty();
            assert!(can_be_woken, "a finished job left its unit open");
            state = self.changed.wait(state).ignore_poison();
        }
    }

    fn running(&self, state: &mut State<F>, is_follow_up: bool) -> RunningJob<'_, 'c, F> {
        state.running_jobs += 1;
        RunningJob {
            queue: self,
            is_follow_up,
        }
    }

    pub(crate) fn push_follow_ups(&self, follow_ups: impl IntoIterator<Item = F>) {
        self.lock().follow_ups.extend(follow_ups);
        self.changed.notify_all();
    }

    pub(crate) fn take_follow_up(&self) -> Option<F> {
        self.lock().follow_ups.pop_front()
    }

    pub(crate) fn has_waiting_follow_ups(&self, count: usize) -> bool {
        self.lock().follow_ups.len() >= count
    }

    pub(crate) fn close_units(&self, count: usize) {
        if count == 0 {
            return;
        }
        self.lock().open_units -= count;
        self.changed.notify_all();
    }

    pub(crate) fn fail(&self, error: Error) {
        self.lock().fail(error);
        self.changed.notify_all();
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.cancel.is_cancelled() || self.lock().is_stopped
    }

    pub(crate) fn into_result(self) -> Result<(), Error> {
        let state = self.state.into_inner().ignore_poison();
        state.failure.map_or(Ok(()), Err)
    }
}

impl<F> State<F> {
    fn fail(&mut self, error: Error) {
        self.is_stopped = true;
        self.failure.get_or_insert(error);
    }
}

pub(crate) fn run_workers(count: usize, work: impl Fn() + Sync) {
    std::thread::scope(|scope| {
        for _ in 1..count {
            let spawned = std::thread::Builder::new().spawn_scoped(scope, &work);
            if spawned.is_err() {
                break;
            }
        }
        work();
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn limits(unit_count: usize, max_open_units: usize) -> QueueLimits {
        QueueLimits {
            unit_count,
            max_open_units,
            max_running_follow_ups: usize::MAX,
        }
    }

    #[test]
    fn every_unit_and_follow_up_runs_once() {
        let cancel = CancelToken::new();
        let queue = WorkQueue::new(limits(1000, 5), &cancel);
        let (units, follow_ups) = (AtomicUsize::new(0), AtomicUsize::new(0));
        run_workers(8, || {
            while let Some((job, _running)) = queue.next_job() {
                match job {
                    Job::Unit(unit) => {
                        units.fetch_add(unit, Ordering::Relaxed);
                        queue.push_follow_ups([unit]);
                    }
                    Job::FollowUp(unit) => {
                        follow_ups.fetch_add(unit, Ordering::Relaxed);
                        queue.close_units(1);
                    }
                }
            }
        });
        let sum = 999 * 1000 / 2;
        assert_eq!(units.into_inner(), sum);
        assert_eq!(follow_ups.into_inner(), sum);
        assert!(queue.into_result().is_ok());
    }

    #[test]
    fn open_units_never_exceed_their_limit() {
        let cancel = CancelToken::new();
        let queue: WorkQueue<'_, ()> = WorkQueue::new(limits(200, 3), &cancel);
        let (open, most_open) = (AtomicUsize::new(0), AtomicUsize::new(0));
        run_workers(8, || {
            while let Some((_job, _running)) = queue.next_job() {
                let now_open = open.fetch_add(1, Ordering::SeqCst) + 1;
                most_open.fetch_max(now_open, Ordering::SeqCst);
                std::thread::yield_now();
                open.fetch_sub(1, Ordering::SeqCst);
                queue.close_units(1);
            }
        });
        assert!(most_open.into_inner() <= 3);
    }

    #[test]
    fn one_at_a_time_follow_ups_keep_their_order() {
        let cancel = CancelToken::new();
        let one_at_a_time = QueueLimits {
            max_running_follow_ups: 1,
            ..limits(1, 1)
        };
        let queue = WorkQueue::new(one_at_a_time, &cancel);
        let seen = Mutex::new(Vec::new());
        run_workers(8, || {
            while let Some((job, _running)) = queue.next_job() {
                match job {
                    Job::Unit(_) => queue.push_follow_ups(0..500),
                    Job::FollowUp(number) => seen.lock().unwrap().push(number),
                }
            }
        });
        assert!(seen.into_inner().unwrap().into_iter().eq(0..500));
    }

    #[test]
    fn failure_and_cancellation_wake_waiting_workers() {
        let cancel = CancelToken::new();
        for stop_by_cancelling in [false, true] {
            let queue: WorkQueue<'_, ()> = WorkQueue::new(limits(10, 1), &cancel);
            run_workers(4, || {
                while let Some((_job, _running)) = queue.next_job() {
                    if stop_by_cancelling {
                        cancel.cancel();
                    } else {
                        queue.fail(Error::NothingToCompress);
                    }
                }
            });
            assert!(queue.into_result().is_err());
        }
    }

    #[test]
    fn a_unit_that_is_never_closed_panics_instead_of_hanging() {
        for threads in [1, 2, 8] {
            let cancel = CancelToken::new();
            let queue: WorkQueue<'_, ()> = WorkQueue::new(limits(10, 1), &cancel);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_workers(threads, || queue.run_jobs(|_| Ok(())));
            }));
            assert!(outcome.is_err());
        }
    }

    #[test]
    fn a_panicking_worker_does_not_leave_the_others_waiting() {
        let cancel = CancelToken::new();
        let queue: WorkQueue<'_, ()> = WorkQueue::new(limits(10, 1), &cancel);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_workers(4, || {
                if let Some((_job, _running)) = queue.next_job() {
                    panic!("worker failed on purpose");
                }
            });
        }));
        assert!(outcome.is_err());
    }
}
