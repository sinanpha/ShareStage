use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

#[derive(Debug)]
struct GateClock {
    accepting: bool,
    start_100ns: Option<i64>,
    pause_started_100ns: Option<i64>,
    accumulated_paused_100ns: i64,
    last_emitted_100ns: i64,
}

impl Default for GateClock {
    fn default() -> Self {
        Self {
            accepting: true,
            start_100ns: None,
            pause_started_100ns: None,
            accumulated_paused_100ns: 0,
            last_emitted_100ns: 0,
        }
    }
}

/// Thread-safe recording gate that tracks pause state and produces monotonic 100ns timestamps.
pub struct RecordGate {
    accepting: AtomicBool,
    clock: Mutex<GateClock>,
}

impl RecordGate {
    /// Creates a new gate initially in the accepting state.
    pub fn new_accepting() -> Self {
        Self {
            accepting: AtomicBool::new(true),
            clock: Mutex::new(GateClock::default()),
        }
    }

    /// Lock-free check indicating whether frames/samples are currently accepted.
    pub fn is_accepting(&self) -> bool {
        self.accepting.load(Ordering::Acquire)
    }

    /// Transitions between accepting and paused states at `now_100ns`.
    pub fn set_accepting(&self, accepting: bool, now_100ns: i64) {
        let mut clock = self.clock.lock();
        if clock.accepting == accepting {
            return;
        }
        clock.accepting = accepting;
        self.accepting.store(accepting, Ordering::Release);

        if !accepting {
            if clock.start_100ns.is_some() {
                clock.pause_started_100ns = Some(now_100ns);
            }
        } else if let Some(pause_start) = clock.pause_started_100ns.take() {
            if clock.start_100ns.is_some() {
                let paused_delta = now_100ns.saturating_sub(pause_start).max(0);
                clock.accumulated_paused_100ns =
                    clock.accumulated_paused_100ns.saturating_add(paused_delta);
            }
        }
    }

    /// Idempotently anchors the recording timeline at `first_frame_100ns`.
    pub fn begin_clock(&self, first_frame_100ns: i64) {
        let mut clock = self.clock.lock();
        if clock.start_100ns.is_none() {
            clock.start_100ns = Some(first_frame_100ns);
            if !clock.accepting {
                clock.pause_started_100ns = Some(first_frame_100ns);
            }
        }
    }

    /// Maps `now_100ns` onto the active recording timeline, or `None` if paused or not started.
    pub fn map_timestamp_100ns(&self, now_100ns: i64) -> Option<i64> {
        if !self.is_accepting() {
            return None;
        }

        let mut clock = self.clock.lock();
        if !clock.accepting || clock.pause_started_100ns.is_some() {
            return None;
        }
        let start = clock.start_100ns?;
        let raw = now_100ns
            .saturating_sub(start)
            .saturating_sub(clock.accumulated_paused_100ns)
            .max(0);
        let ts = raw.max(clock.last_emitted_100ns);
        clock.last_emitted_100ns = ts;
        Some(ts)
    }

    /// Returns total active (non-paused) elapsed milliseconds up to `now_100ns`.
    pub fn active_elapsed_ms(&self, now_100ns: i64) -> u64 {
        let clock = self.clock.lock();
        let Some(start) = clock.start_100ns else {
            return 0;
        };
        let effective_now = clock.pause_started_100ns.unwrap_or(now_100ns);
        let elapsed_100ns = effective_now
            .saturating_sub(start)
            .saturating_sub(clock.accumulated_paused_100ns)
            .max(0);
        (elapsed_100ns / 10_000) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS_100NS: i64 = 10_000;
    const SEC_100NS: i64 = 10_000_000;

    #[test]
    fn returns_none_and_zero_elapsed_before_begin_clock() {
        let gate = RecordGate::new_accepting();
        assert!(gate.is_accepting());
        assert_eq!(gate.map_timestamp_100ns(1_000), None);
        assert_eq!(gate.active_elapsed_ms(5 * SEC_100NS), 0);
    }

    #[test]
    fn pre_start_pause_and_resume_do_not_corrupt_clock() {
        let gate = RecordGate::new_accepting();
        gate.set_accepting(false, 1_000);
        assert!(!gate.is_accepting());
        gate.set_accepting(true, 5 * SEC_100NS);
        assert!(gate.is_accepting());

        gate.begin_clock(6 * SEC_100NS);
        assert_eq!(gate.map_timestamp_100ns(6 * SEC_100NS), Some(0));
        assert_eq!(gate.map_timestamp_100ns(7 * SEC_100NS), Some(SEC_100NS));
        assert_eq!(gate.active_elapsed_ms(7 * SEC_100NS), 1_000);
    }

    #[test]
    fn pause_before_begin_clock_while_still_paused_anchors_cleanly() {
        let gate = RecordGate::new_accepting();
        gate.set_accepting(false, 1_000);
        gate.begin_clock(5 * SEC_100NS);

        // Still paused: no frames emitted, elapsed frozen at 0
        assert_eq!(gate.map_timestamp_100ns(6 * SEC_100NS), None);
        assert_eq!(gate.active_elapsed_ms(8 * SEC_100NS), 0);

        // Resume at 10s
        gate.set_accepting(true, 10 * SEC_100NS);
        assert_eq!(gate.active_elapsed_ms(10 * SEC_100NS), 0);
        assert_eq!(gate.map_timestamp_100ns(10 * SEC_100NS), Some(0));
        assert_eq!(
            gate.map_timestamp_100ns(12 * SEC_100NS),
            Some(2 * SEC_100NS)
        );
        assert_eq!(gate.active_elapsed_ms(12 * SEC_100NS), 2_000);
    }

    #[test]
    fn single_pause_freezes_elapsed_and_subtracts_pause_duration() {
        let gate = RecordGate::new_accepting();
        gate.begin_clock(10 * SEC_100NS);
        assert_eq!(gate.map_timestamp_100ns(10 * SEC_100NS), Some(0));
        assert_eq!(
            gate.map_timestamp_100ns(12 * SEC_100NS),
            Some(2 * SEC_100NS)
        );
        assert_eq!(gate.active_elapsed_ms(12 * SEC_100NS), 2_000);

        // Pause at 13s
        gate.set_accepting(false, 13 * SEC_100NS);
        assert_eq!(gate.map_timestamp_100ns(14 * SEC_100NS), None);
        assert_eq!(gate.active_elapsed_ms(13 * SEC_100NS), 3_000);
        assert_eq!(gate.active_elapsed_ms(50 * SEC_100NS), 3_000);

        // Resume at 23s (10s pause)
        gate.set_accepting(true, 23 * SEC_100NS);
        assert_eq!(gate.active_elapsed_ms(23 * SEC_100NS), 3_000);
        assert_eq!(
            gate.map_timestamp_100ns(24 * SEC_100NS),
            Some(4 * SEC_100NS)
        );
        assert_eq!(gate.active_elapsed_ms(24 * SEC_100NS), 4_000);
    }

    #[test]
    fn rapid_zero_duration_and_multi_second_pause_resume_stay_monotonic() {
        let gate = RecordGate::new_accepting();
        let mut t = 100 * SEC_100NS;
        gate.begin_clock(t);

        let mut emitted = Vec::new();
        emitted.push(gate.map_timestamp_100ns(t).unwrap());

        // Rapid 0-duration pause/resume cycles at the exact same timestamp
        for _ in 0..25 {
            gate.set_accepting(false, t);
            assert_eq!(gate.map_timestamp_100ns(t), None);
            gate.set_accepting(true, t);
            emitted.push(gate.map_timestamp_100ns(t).unwrap());
        }

        // Advance, multi-second pause, resume, plus backward clock jitter
        t += 500 * MS_100NS;
        emitted.push(gate.map_timestamp_100ns(t).unwrap());

        gate.set_accepting(false, t);
        let pause_end = t + 4 * SEC_100NS;
        gate.set_accepting(true, pause_end);
        // Jitter slightly earlier than pause_end
        emitted.push(gate.map_timestamp_100ns(pause_end - 50 * MS_100NS).unwrap());
        emitted.push(
            gate.map_timestamp_100ns(pause_end + 100 * MS_100NS)
                .unwrap(),
        );

        for pair in emitted.windows(2) {
            assert!(
                pair[1] >= pair[0],
                "timestamps not monotonic: {} -> {}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(gate.active_elapsed_ms(pause_end + 100 * MS_100NS), 600);
    }
}
