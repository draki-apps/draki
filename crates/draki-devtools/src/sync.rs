//! Poison-tolerant lock helpers.
//!
//! DevTools state is diagnostic, never authoritative: a panic on one thread (for example inside a
//! user-supplied screenshot handler or a render callback holding a hub lock) must never cascade
//! into a second panic on the UI thread or the JSON-RPC runtime. Every helper here recovers the
//! inner guard from a [`PoisonError`] instead of panicking.

use std::sync::{
    Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
    WaitTimeoutResult,
};
use std::time::Duration;

/// Locks `mutex`, recovering the guard if a previous holder panicked.
#[inline]
pub(crate) fn lock_or_recover<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Acquires a shared read guard on `lock`, recovering it if a previous writer panicked.
#[inline]
pub(crate) fn read_or_recover<T: ?Sized>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

/// Acquires an exclusive write guard on `lock`, recovering it if a previous writer panicked.
#[inline]
pub(crate) fn write_or_recover<T: ?Sized>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

/// Waits on `condvar` for at most `timeout`, recovering the guard if the mutex was poisoned.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[inline]
pub(crate) fn wait_timeout_or_recover<'a, T>(
    condvar: &Condvar,
    guard: MutexGuard<'a, T>,
    timeout: Duration,
) -> (MutexGuard<'a, T>, WaitTimeoutResult) {
    condvar
        .wait_timeout(guard, timeout)
        .unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn helpers_recover_poisoned_mutex_rwlock_and_condvar_without_panicking() {
        let mutex = Arc::new(Mutex::new(1_u32));
        let rw = Arc::new(RwLock::new(String::from("ok")));

        let m2 = Arc::clone(&mutex);
        let r2 = Arc::clone(&rw);
        let joined = std::thread::spawn(move || {
            let _m = m2.lock().unwrap_or_else(PoisonError::into_inner);
            let _w = r2.write().unwrap_or_else(PoisonError::into_inner);
            panic!("intentional poison");
        })
        .join();
        assert!(joined.is_err());
        assert!(mutex.is_poisoned());
        assert!(rw.is_poisoned());

        *lock_or_recover(&mutex) += 1;
        assert_eq!(*lock_or_recover(&mutex), 2);
        write_or_recover(&rw).push('!');
        assert_eq!(read_or_recover(&rw).as_str(), "ok!");

        let cv = Condvar::new();
        let guard = lock_or_recover(&mutex);
        let (guard, res) = wait_timeout_or_recover(&cv, guard, Duration::from_millis(1));
        assert!(res.timed_out());
        assert_eq!(*guard, 2);
    }
}
