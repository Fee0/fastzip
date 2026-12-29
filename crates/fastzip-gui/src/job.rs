use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use fastzip_core::Event;
use iced::Task;
use iced::futures::SinkExt;
use iced::futures::channel::{mpsc, oneshot};
use iced::futures::executor::block_on;

use crate::failure::Failure;

const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Debug)]
pub enum Update<T> {
    Sampled(Sample),
    Finished(T),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub total_bytes: Option<u64>,
    pub done_bytes: u64,
    pub entry: String,
}

#[derive(Default)]
pub struct Monitor {
    has_started: AtomicBool,
    total_bytes: AtomicU64,
    done_bytes: AtomicU64,
    wants_entry: AtomicBool,
    entry: Mutex<String>,
}

impl Monitor {
    pub fn record(&self, event: Event<'_>) {
        match event {
            Event::Started { total_bytes } => {
                self.total_bytes.store(total_bytes, Ordering::Relaxed);
                self.has_started.store(true, Ordering::Release);
            }
            Event::Advanced { done_bytes, entry } => {
                self.done_bytes.fetch_max(done_bytes, Ordering::Relaxed);
                if self.wants_entry.load(Ordering::Relaxed)
                    && self.wants_entry.swap(false, Ordering::Relaxed)
                {
                    let mut current = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
                    entry.clone_into(&mut current);
                }
            }
            _ => {}
        }
    }

    fn sample(&self) -> Sample {
        let has_started = self.has_started.load(Ordering::Acquire);
        let sample = Sample {
            total_bytes: has_started.then(|| self.total_bytes.load(Ordering::Relaxed)),
            done_bytes: self.done_bytes.load(Ordering::Relaxed),
            entry: self
                .entry
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        };
        self.wants_entry.store(true, Ordering::Relaxed);
        sample
    }
}

pub fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Task<Result<T, Failure>> {
    let (finish, finished) = oneshot::channel();
    thread::spawn(move || {
        let _ = finish.send(work());
    });
    Task::perform(finished, |outcome| {
        outcome.unwrap_or_else(|_| Err(Failure::crashed()))
    })
}

pub fn after(delay: Duration) -> Task<()> {
    run(move || {
        thread::sleep(delay);
        Ok(())
    })
    .map(|_| ())
}

pub fn run_monitored<T: From<Failure> + Send + 'static>(
    work: impl FnOnce(&Monitor) -> T + Send + 'static,
) -> Task<Update<T>> {
    let (mut updates, receiver) = mpsc::channel(1);
    thread::spawn(move || {
        let monitor = Arc::new(Monitor::default());
        monitor.wants_entry.store(true, Ordering::Relaxed);
        let (finish, finished) = sync_channel(1);
        let worker_monitor = Arc::clone(&monitor);
        thread::spawn(move || {
            let _ = finish.send(work(&worker_monitor));
        });
        let outcome = loop {
            match finished.recv_timeout(SAMPLE_INTERVAL) {
                Ok(outcome) => break outcome,
                Err(RecvTimeoutError::Disconnected) => break Failure::crashed().into(),
                Err(RecvTimeoutError::Timeout) => {
                    let _ = updates.try_send(Update::Sampled(monitor.sample()));
                }
            }
        };
        let _ = block_on(updates.send(Update::Finished(outcome)));
    });
    Task::stream(receiver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_never_goes_back_and_names_the_current_entry() {
        let monitor = Monitor::default();
        assert_eq!(monitor.sample().total_bytes, None);
        monitor.record(Event::Started { total_bytes: 10 });
        for (done_bytes, entry) in [(6, "a"), (4, "b")] {
            monitor.record(Event::Advanced { done_bytes, entry });
        }
        assert_eq!(
            monitor.sample(),
            Sample {
                total_bytes: Some(10),
                done_bytes: 6,
                entry: "a".to_owned(),
            }
        );
    }
}
