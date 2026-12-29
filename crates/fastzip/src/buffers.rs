use std::sync::{Mutex, MutexGuard};

use crate::sync::IgnorePoison;

pub(crate) struct BufferPool {
    spare: Mutex<Vec<Vec<u8>>>,
    longest_kept: usize,
}

impl Default for BufferPool {
    fn default() -> Self {
        Self::keeping_up_to(usize::MAX)
    }
}

impl BufferPool {
    pub(crate) fn keeping_up_to(longest_kept: usize) -> Self {
        Self {
            spare: Mutex::default(),
            longest_kept,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Vec<u8>>> {
        self.spare.lock().ignore_poison()
    }

    pub(crate) fn take_with_old_content(&self) -> Vec<u8> {
        self.lock().pop().unwrap_or_default()
    }

    pub(crate) fn take_empty(&self) -> Vec<u8> {
        let mut buffer = self.take_with_old_content();
        buffer.clear();
        buffer
    }

    pub(crate) fn put_back(&self, buffer: Vec<u8>) {
        if buffer.capacity() > 0 && buffer.len() <= self.longest_kept {
            self.lock().push(buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_grown_beyond_the_limit_are_not_kept() {
        let pool = BufferPool::keeping_up_to(100);
        pool.put_back(vec![1; 101]);
        assert!(pool.take_with_old_content().is_empty());
        pool.put_back(vec![1; 100]);
        assert_eq!(pool.take_with_old_content().len(), 100);
    }
}
