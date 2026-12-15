use std::sync::atomic::{AtomicU8, Ordering};

const GATE_BLOCKED: u8 = 0;
const GATE_ACCEPTING: u8 = 1;

/// Atomic fail-closed gate controlling whether WGC frame callbacks are accepted or dropped.
#[derive(Debug)]
pub struct FrameGate {
    state: AtomicU8,
}

impl FrameGate {
    /// Creates a new frame gate initialized in the blocked (fail-closed) state.
    pub fn new_blocked() -> Self {
        Self {
            state: AtomicU8::new(GATE_BLOCKED),
        }
    }

    /// Updates whether incoming frames should be accepted (`true`) or dropped (`false`).
    pub fn set_accepting(&self, accepting: bool) {
        let value = if accepting {
            GATE_ACCEPTING
        } else {
            GATE_BLOCKED
        };
        self.state.store(value, Ordering::SeqCst);
    }

    /// Returns `true` when frames are currently accepted.
    pub fn is_accepting(&self) -> bool {
        self.state.load(Ordering::SeqCst) == GATE_ACCEPTING
    }
}

impl Default for FrameGate {
    fn default() -> Self {
        Self::new_blocked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_gate_defaults_blocked_and_toggles_atomically() {
        let g = FrameGate::new_blocked();
        assert!(!g.is_accepting());
        g.set_accepting(true);
        assert!(g.is_accepting());
        g.set_accepting(false);
        assert!(!g.is_accepting());
    }
}
