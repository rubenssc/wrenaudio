#[derive(Debug, PartialEq, Eq)]
pub enum PopOutcome<T> {
    Frame(T),
    MissingForPlc,
    Underrun,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JitterStats {
    pub jitter_ms: f64,
    pub target_depth_ms: u32,
    pub buffered_frames: usize,
    pub received: u64,
    pub dropped: u64,
    pub missing: u64,
    pub underruns: u64,
}

pub struct AdaptiveJitterBuffer<T> {
    slots: Vec<Option<(u32, T)>>,
    mask: usize,
    len: usize,
    // Removal only advances the head, so this stays valid until len reaches zero.
    furthest: u32,
    next: Option<u32>,
    timing: Option<(u32, u64)>,
    playing: bool,
    has_played: bool,
    frame_ms: u32,
    min_ms: u32,
    max_ms: u32,
    capacity: u32,
    stats: JitterStats,
}

fn distance(seq: u32, origin: u32) -> i32 {
    seq.wrapping_sub(origin) as i32
}

impl<T> AdaptiveJitterBuffer<T> {
    pub fn new(frame_ms: u32, min_ms: u32, max_ms: u32) -> Self {
        assert!(frame_ms > 0 && min_ms <= max_ms);
        let capacity = max_ms
            .div_ceil(frame_ms)
            .max(1)
            .saturating_mul(2)
            .min(i32::MAX as u32);
        // Keep the rounded slot count representable as a positive Kotlin Int too.
        assert!(capacity <= 1 << 30);
        let slot_count = (capacity as usize).next_power_of_two();
        Self {
            slots: std::iter::repeat_with(|| None).take(slot_count).collect(),
            mask: slot_count - 1,
            len: 0,
            furthest: 0,
            next: None,
            timing: None,
            playing: false,
            has_played: false,
            frame_ms,
            min_ms,
            max_ms,
            capacity,
            stats: JitterStats {
                target_depth_ms: min_ms,
                ..JitterStats::default()
            },
        }
    }

    fn index(&self, seq: u32) -> usize {
        seq as usize & self.mask
    }

    fn get(&self, seq: u32) -> Option<&T> {
        self.slots[self.index(seq)]
            .as_ref()
            .filter(|(stored, _)| *stored == seq)
            .map(|(_, frame)| frame)
    }

    fn remove(&mut self, seq: u32) -> Option<T> {
        let index = self.index(seq);
        let slot = &mut self.slots[index];
        if slot.as_ref().is_some_and(|(stored, _)| *stored == seq) {
            self.len -= 1;
            slot.take().map(|(_, frame)| frame)
        } else {
            None
        }
    }

    fn queued_span_frames(&self) -> u32 {
        match self.next {
            Some(next) if self.len != 0 => self
                .furthest
                .wrapping_sub(next)
                .saturating_add(1)
                .min(self.capacity),
            _ => 0,
        }
    }

    /// Arrival time is measured on a monotonic clock in milliseconds.
    pub fn push(&mut self, seq: u32, arrival_ms: u64, frame: T) -> bool {
        let mut next = self.next.unwrap_or(seq);
        let offset = distance(seq, next);
        if self.get(seq).is_some() || (offset < 0 && self.has_played) {
            self.stats.dropped += 1;
            return false;
        }
        if offset >= self.capacity as i32 {
            self.stats.dropped += self.len as u64;
            self.slots.fill_with(|| None);
            self.len = 0;
            self.playing = false;
            self.has_played = false;
            self.timing = None;
            next = seq;
        } else if offset < 0 {
            if self.len != 0 && self.furthest.wrapping_sub(seq) >= self.capacity {
                self.stats.dropped += 1;
                return false;
            }
            next = seq;
        }
        self.next = Some(next);
        match self.timing {
            Some((last_seq, last_ms)) if distance(seq, last_seq) > 0 => {
                let expected = f64::from(distance(seq, last_seq)) * f64::from(self.frame_ms);
                let delta = (arrival_ms.saturating_sub(last_ms) as f64 - expected).abs();
                let divisor = if delta > self.stats.jitter_ms {
                    8.0
                } else {
                    32.0
                };
                self.stats.jitter_ms += (delta - self.stats.jitter_ms) / divisor;
                self.timing = Some((seq, arrival_ms));
            }
            None => self.timing = Some((seq, arrival_ms)),
            _ => {}
        }
        self.stats.target_depth_ms = (f64::from(self.min_ms) + 4.0 * self.stats.jitter_ms)
            .ceil()
            .clamp(f64::from(self.min_ms), f64::from(self.max_ms))
            as u32;
        if self.len == 0 || distance(seq, self.furthest) > 0 {
            self.furthest = seq;
        }
        let index = self.index(seq);
        debug_assert!(self.slots[index].is_none());
        self.slots[index] = Some((seq, frame));
        self.len += 1;
        self.stats.received += 1;
        true
    }

    /// Call once per codec frame on the playout clock.
    pub fn pop(&mut self) -> PopOutcome<T> {
        if let Some(next) = self.next {
            let depth = self.stats.target_depth_ms.div_ceil(self.frame_ms).max(1);
            if !self.playing {
                self.playing = self.queued_span_frames() >= depth;
            }
            if self.playing && self.len != 0 {
                self.has_played = true;
                self.next = Some(next.wrapping_add(1));
                if let Some(frame) = self.remove(next) {
                    return PopOutcome::Frame(frame);
                }
                self.stats.missing += 1;
                return PopOutcome::MissingForPlc;
            }
        }
        self.playing = false;
        self.stats.underruns += 1;
        PopOutcome::Underrun
    }

    /// After a PLC outcome, this can supply the following frame for in-band FEC.
    pub fn peek_next(&self) -> Option<&T> {
        self.next.and_then(|seq| self.get(seq))
    }

    pub fn buffered_ms(&self) -> u32 {
        self.buffered_span_ms()
    }

    /// Playout duration through the furthest queued packet, including gaps.
    pub fn buffered_span_ms(&self) -> u32 {
        self.queued_span_frames().saturating_mul(self.frame_ms)
    }

    pub fn target_depth_ms(&self) -> u32 {
        self.stats.target_depth_ms
    }

    /// Re-anchor jitter timing across sparse DTX silence intervals.
    pub fn reset_timing(&mut self) {
        self.timing = None;
    }

    /// Drop old queued frames while playing; skipped gaps are not packet drops.
    pub fn trim_excess(&mut self, max_frames: usize) -> usize {
        let Some(mut next) = self.next.filter(|_| self.playing) else {
            return 0;
        };
        let skip = (self.queued_span_frames() as usize).saturating_sub(max_frames);
        let mut dropped = 0;
        for _ in 0..skip {
            if self.remove(next).is_some() {
                dropped += 1;
            }
            next = next.wrapping_add(1);
        }
        self.next = Some(next);
        self.stats.dropped += dropped as u64;
        dropped
    }

    pub fn stats(&self) -> JitterStats {
        JitterStats {
            buffered_frames: self.len,
            ..self.stats
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AdaptiveJitterBuffer, PopOutcome};

    #[test]
    fn ring_rewinds_and_wraps() {
        let mut buffer = AdaptiveJitterBuffer::new(5, 10, 15);
        assert!(buffer.push(0, 10, 0));
        assert!(buffer.push(u32::MAX, 11, 1));
        assert!(!buffer.push(u32::MAX, 12, 2));
        assert_eq!(buffer.pop(), PopOutcome::Frame(1));
        assert_eq!(buffer.pop(), PopOutcome::Frame(0));
        assert!(!buffer.push(u32::MAX, 13, 3));
        assert!(buffer.push(5, 35, 5));
        assert_eq!(buffer.pop(), PopOutcome::MissingForPlc);
        assert!(buffer.push(7, 45, 7)); // Reuses MAX's slot.
        assert!(buffer.push(8, 50, 8)); // Out of window: clears the old packets.
        assert_eq!(buffer.peek_next(), Some(&8));
        assert_eq!(buffer.stats().buffered_frames, 1);
    }

    #[test]
    fn missing_frame_can_peek_for_fec() {
        let mut buffer = AdaptiveJitterBuffer::new(5, 10, 30);
        assert!(buffer.push(10, 0, 10));
        assert!(buffer.push(12, 10, 12));
        assert_eq!(buffer.pop(), PopOutcome::Frame(10));
        assert_eq!(buffer.pop(), PopOutcome::MissingForPlc);
        assert_eq!(buffer.peek_next(), Some(&12));
        assert_eq!(buffer.pop(), PopOutcome::Frame(12));
        assert_eq!(buffer.peek_next(), None);
    }

    #[test]
    fn jitter_attacks_fast_and_decays_gently() {
        let mut buffer = AdaptiveJitterBuffer::new(5, 10, 50);
        assert!(buffer.push(10, 0, ()));
        assert!(buffer.push(11, 45, ()));
        assert_eq!(buffer.target_depth_ms(), 30);
        assert!(buffer.push(12, 50, ()));
        assert_eq!(buffer.target_depth_ms(), 30);
        assert!(buffer.push(13, 55, ()));
        assert_eq!(buffer.target_depth_ms(), 29);
    }

    #[test]
    fn trim_uses_span_and_only_counts_skipped_packets() {
        let mut buffer = AdaptiveJitterBuffer::new(5, 5, 30);
        assert!(buffer.push(20, 0, 20));
        assert!(buffer.push(21, 5, 21));
        assert!(buffer.push(25, 25, 25));
        assert_eq!(buffer.trim_excess(0), 0);
        assert_eq!(buffer.pop(), PopOutcome::Frame(20));
        assert_eq!(buffer.buffered_ms(), 25);
        assert_eq!(buffer.trim_excess(2), 1);
        assert_eq!(buffer.buffered_span_ms(), 10);
        assert_eq!(buffer.stats().dropped, 1);
        assert_eq!(buffer.pop(), PopOutcome::MissingForPlc);
        assert_eq!(buffer.trim_excess(0), 1);
        assert_eq!(buffer.buffered_ms(), 0);
        assert_eq!(buffer.stats().dropped, 2);
        assert_eq!(buffer.pop(), PopOutcome::Underrun);
    }
}
