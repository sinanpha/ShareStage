use std::collections::VecDeque;

use parking_lot::Mutex;

/// Thread-safe bounded PCM float ring buffer that drops oldest samples on overflow.
pub struct AudioRingBuffer {
    capacity: usize,
    buf: Mutex<VecDeque<f32>>,
}

impl AudioRingBuffer {
    /// Creates a ring buffer holding up to `capacity_samples`.
    pub fn new(capacity_samples: usize) -> Self {
        Self {
            capacity: capacity_samples,
            buf: Mutex::new(VecDeque::with_capacity(capacity_samples)),
        }
    }

    /// Appends samples, dropping the oldest samples if capacity is exceeded.
    pub fn push(&self, samples: &[f32]) {
        if self.capacity == 0 || samples.is_empty() {
            return;
        }
        let mut buf = self.buf.lock();
        if samples.len() >= self.capacity {
            buf.clear();
            buf.extend(&samples[samples.len() - self.capacity..]);
            return;
        }
        let overflow = (buf.len() + samples.len()).saturating_sub(self.capacity);
        if overflow > 0 {
            buf.drain(..overflow);
        }
        buf.extend(samples.iter().copied());
    }

    /// Pops up to `dst.len()` samples into `dst`, zero-filling any unfilled tail, and returns the popped count.
    pub fn pop_into(&self, dst: &mut [f32]) -> usize {
        let mut buf = self.buf.lock();
        let count = dst.len().min(buf.len());
        for slot in &mut dst[..count] {
            *slot = buf.pop_front().unwrap_or(0.0);
        }
        dst[count..].fill(0.0);
        count
    }

    /// Drops every queued sample.
    pub fn clear(&self) {
        self.buf.lock().clear();
    }

    /// Returns the number of samples currently queued in the ring buffer.
    pub fn len(&self) -> usize {
        self.buf.lock().len()
    }

    /// Returns `true` when the ring buffer contains no queued samples.
    pub fn is_empty(&self) -> bool {
        self.buf.lock().is_empty()
    }
}

fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample
    }
}

/// Mixes `app` and `mic` float PCM streams into clamped `i16` output samples.
pub fn mix_stereo_i16(app: &[f32], mic: &[f32], out: &mut [i16]) {
    let min_i16 = i16::MIN as f64;
    let max_i16 = i16::MAX as f64;

    for (i, slot) in out.iter_mut().enumerate() {
        let a = sanitize_sample(app.get(i).copied().unwrap_or(0.0));
        let m = sanitize_sample(mic.get(i).copied().unwrap_or(0.0));
        let sum = sanitize_sample(a + m).clamp(-1.0, 1.0) as f64;
        let scaled = if sum >= 0.0 {
            (sum * max_i16).round()
        } else {
            (sum * (-min_i16)).round()
        };
        *slot = scaled.clamp(min_i16, max_i16) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_drops_everything_queued_and_later_pushes_still_arrive() {
        let ring = AudioRingBuffer::new(16);
        ring.push(&[0.1, 0.2, 0.3]);
        ring.clear();
        assert!(ring.is_empty());
        ring.push(&[0.4]);
        let mut out = [0.0f32; 2];
        assert_eq!(ring.pop_into(&mut out), 1);
        assert_eq!(out, [0.4, 0.0]);
    }

    #[test]
    fn mix_empty_silence_produces_zeros() {
        let mut out = [123i16; 4];
        mix_stereo_i16(&[], &[], &mut out);
        assert_eq!(out, [0, 0, 0, 0]);
    }

    #[test]
    fn mix_single_source_passthrough_app_and_mic() {
        let app = [0.0f32, 0.5, -0.5, 1.0, -1.0];
        let mut out = [0i16; 5];
        mix_stereo_i16(&app, &[], &mut out);
        assert_eq!(out[0], 0);
        assert!(out[1] > 16_000 && out[1] < 16_500);
        assert!(out[2] < -16_000 && out[2] > -16_500);
        assert_eq!(out[3], i16::MAX);
        assert_eq!(out[4], i16::MIN);

        let mic = [0.25f32, -0.25];
        let mut mic_out = [0i16; 2];
        mix_stereo_i16(&[], &mic, &mut mic_out);
        assert!(mic_out[0] > 8_000 && mic_out[0] < 8_300);
        assert!(mic_out[1] < -8_000 && mic_out[1] > -8_300);
    }

    #[test]
    fn mix_sums_clamps_without_wraparound_and_handles_nan() {
        let app = [0.8f32, -0.9, f32::NAN, 0.5];
        let mic = [0.7f32, -0.8, 0.5, f32::NAN];
        let mut out = [0i16; 4];
        mix_stereo_i16(&app, &mic, &mut out);
        assert_eq!(out[0], i16::MAX);
        assert_eq!(out[1], i16::MIN);
        assert!(out[2] > 16_000 && out[2] < 16_500);
        assert!(out[3] > 16_000 && out[3] < 16_500);

        let nan_both = [f32::NAN];
        let mut nan_out = [99i16; 1];
        mix_stereo_i16(&nan_both, &nan_both, &mut nan_out);
        assert_eq!(nan_out[0], 0);
    }

    #[test]
    fn ring_buffer_preserves_fifo_and_drops_oldest_on_overflow() {
        let rb = AudioRingBuffer::new(4);
        rb.push(&[1.0, 2.0]);
        rb.push(&[3.0, 4.0, 5.0]);

        let mut dst = [99.0f32; 6];
        let popped = rb.pop_into(&mut dst);
        assert_eq!(popped, 4);
        assert_eq!(dst, [2.0, 3.0, 4.0, 5.0, 0.0, 0.0]);

        // Single push larger than capacity retains newest `capacity` samples
        rb.push(&[10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);
        let mut dst2 = [0.0f32; 4];
        assert_eq!(rb.pop_into(&mut dst2), 4);
        assert_eq!(dst2, [30.0, 40.0, 50.0, 60.0]);

        // Zero-capacity ring buffer does not panic
        let zero_rb = AudioRingBuffer::new(0);
        zero_rb.push(&[1.0, 2.0]);
        let mut empty = [5.0f32; 2];
        assert_eq!(zero_rb.pop_into(&mut empty), 0);
        assert_eq!(empty, [0.0, 0.0]);
    }

    #[test]
    fn ring_buffer_len_and_is_empty_track_queued_samples() {
        let rb = AudioRingBuffer::new(8);
        assert!(rb.is_empty());
        assert_eq!(rb.len(), 0);
        rb.push(&[1.0, 2.0, 3.0]);
        assert!(!rb.is_empty());
        assert_eq!(rb.len(), 3);
        let mut dst = [0.0f32; 2];
        assert_eq!(rb.pop_into(&mut dst), 2);
        assert_eq!(rb.len(), 1);
        assert_eq!(rb.pop_into(&mut dst), 1);
        assert!(rb.is_empty());
    }
}
