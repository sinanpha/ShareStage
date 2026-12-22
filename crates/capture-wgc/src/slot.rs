use parking_lot::Mutex;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

/// Single captured D3D11 frame texture and its pixel dimensions.
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
    /// Whether a good part of the window changed, as in a video, and not just a caret or a button.
    pub large_change: bool,
}

// SAFETY: `ID3D11Texture2D` is a free-threaded Direct3D 11 resource whose COM reference counting
// and immutable metadata queries (`GetDesc`) are thread-safe across WinRT MTA capture threads and
// the Main STA compositor thread; all `ID3D11DeviceContext` rendering stays on the Main Thread.
unsafe impl Send for CapturedFrame {}
unsafe impl Sync for CapturedFrame {}

/// Single-item latest-wins frame slot that drops any stale unread entry on publish.
#[derive(Debug)]
pub struct LatestFrameSlot<T = CapturedFrame> {
    inner: Mutex<Option<T>>,
}

impl<T> LatestFrameSlot<T> {
    /// Creates an empty slot.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    /// Publishes `item`, dropping any previously unread stale item outside the slot lock.
    pub fn publish(&self, item: T) {
        let stale = {
            let mut guard = self.inner.lock();
            guard.replace(item)
        };
        drop(stale);
    }

    /// Takes the latest available item, leaving the slot empty.
    pub fn take_latest(&self) -> Option<T> {
        self.inner.lock().take()
    }

    /// Drops any buffered item from the slot outside the slot lock.
    pub fn clear(&self) {
        let stale = {
            let mut guard = self.inner.lock();
            guard.take()
        };
        drop(stale);
    }
}

impl<T> Default for LatestFrameSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct DropTracker(u32, Arc<AtomicUsize>);
    impl Drop for DropTracker {
        fn drop(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn latest_frame_slot_drops_stale_entries() {
        let slot = LatestFrameSlot::<u32>::new();
        slot.publish(1);
        slot.publish(2);
        assert_eq!(slot.take_latest(), Some(2));
        assert_eq!(slot.take_latest(), None);

        let drops = Arc::new(AtomicUsize::new(0));
        let tracked = LatestFrameSlot::<DropTracker>::new();
        tracked.publish(DropTracker(10, Arc::clone(&drops)));
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        tracked.publish(DropTracker(20, Arc::clone(&drops)));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        let latest = tracked.take_latest().expect("latest item present");
        assert_eq!(latest.0, 20);
        drop(latest);
        assert_eq!(drops.load(Ordering::SeqCst), 2);

        tracked.publish(DropTracker(30, Arc::clone(&drops)));
        tracked.clear();
        assert_eq!(drops.load(Ordering::SeqCst), 3);
        assert!(tracked.take_latest().is_none());
    }
}
