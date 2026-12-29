use std::sync::LockResult;

pub(crate) trait IgnorePoison {
    type Content;

    fn ignore_poison(self) -> Self::Content;
}

impl<T> IgnorePoison for LockResult<T> {
    type Content = T;

    fn ignore_poison(self) -> T {
        self.unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
