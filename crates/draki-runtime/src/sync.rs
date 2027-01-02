//! Poison-tolerant synchronization helpers for `std::sync::{Mutex, RwLock}`.
//!
//! Recovering the inner guard via `PoisonError::into_inner` ensures that an isolated panic
//! in one plugin, listener, or background worker never cascades into host-wide lock panics.

use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Acquires `mutex`, recovering the inner guard if a previous holder panicked.
#[inline]
pub fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Acquires a shared read guard on `lock`, recovering the inner guard if poisoned.
#[inline]
pub fn read_or_recover<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Acquires an exclusive write guard on `lock`, recovering the inner guard if poisoned.
#[inline]
pub fn write_or_recover<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn lock_or_recover_recovers_after_mutex_poison() {
        let mutex = Arc::new(Mutex::new(vec![1_u32]));
        let writer = Arc::clone(&mutex);
        let join = std::thread::spawn(move || {
            let mut guard = writer.lock().unwrap();
            guard.push(2);
            panic!("simulated mutex holder panic");
        });
        assert!(join.join().is_err());
        assert!(mutex.is_poisoned());

        let mut recovered = lock_or_recover(&mutex);
        assert_eq!(*recovered, vec![1, 2]);
        recovered.push(3);
        drop(recovered);

        assert_eq!(*lock_or_recover(&mutex), vec![1, 2, 3]);
    }

    #[test]
    fn read_and_write_or_recover_recover_after_rwlock_poison() {
        let rw = Arc::new(RwLock::new(String::from("init")));
        let writer = Arc::clone(&rw);
        let join = std::thread::spawn(move || {
            let mut guard = writer.write().unwrap();
            guard.push_str(":partial");
            panic!("simulated rwlock writer panic");
        });
        assert!(join.join().is_err());
        assert!(rw.is_poisoned());

        assert_eq!(&*read_or_recover(&rw), "init:partial");
        {
            let mut guard = write_or_recover(&rw);
            guard.push_str(":healed");
        }
        assert_eq!(&*read_or_recover(&rw), "init:partial:healed");
    }
}
