//! OS wake lock held during live output and batch runs, so a sleeping display or idle timer
//! never stalls an overnight queue. Released automatically when dropped.
//!
//! On phones this is a no-op: the apps keep the screen on through UIKit / the Android window.

#[cfg(any(target_os = "ios", target_os = "android"))]
type Inner = std::convert::Infallible;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
type Inner = keepawake::KeepAwake;

/// An acquired (or unavailable) wake lock.
pub struct WakeLock {
    inner: Option<Inner>,
}

impl std::fmt::Debug for WakeLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WakeLock")
            .field("active", &self.is_active())
            .finish()
    }
}

impl WakeLock {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    pub fn acquire(_reason: &str) -> Self {
        Self { inner: None }
    }

    /// Prevents idle and system sleep (the display may still turn off). Failure — e.g. no D-Bus
    /// session in a container — is logged and the work continues without a lock.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    pub fn acquire(reason: &str) -> Self {
        let result = keepawake::Builder::default()
            .display(false)
            .idle(true)
            .sleep(true)
            .reason(reason)
            .app_name("Holy Crop")
            .app_reverse_domain("com.holycrop.studio")
            .create();
        match result {
            Ok(lock) => {
                tracing::debug!(reason, "wake lock acquired");
                Self { inner: Some(lock) }
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not acquire a wake lock; the computer may sleep");
                Self { inner: None }
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.inner.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquiring_never_panics() {
        let lock = WakeLock::acquire("test");
        let _ = lock.is_active();
        drop(lock);
    }
}
