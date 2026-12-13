//! Dictation signal monitoring. Measure on the writer, never on the device
//! callback. The controller can still warn when callbacks stop altogether.
use super::Frame;
use std::time::{Duration, Instant};

const SILENCE: Duration = Duration::from_secs(5);
const CUE_GUARD: Duration = Duration::from_millis(800);

pub(super) struct Meter {
    frames: u32,
    window: u32,
    sums: [f64; 2],
    squares: [f64; 2],
    previous: bool,
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        Self {
            frames: 0,
            window: (rate / 20).max(1),
            sums: [0.; 2],
            squares: [0.; 2],
            previous: false,
        }
    }

    pub fn push(&mut self, frame: Frame) -> bool {
        for (i, v) in frame.into_iter().enumerate() {
            if v.is_finite() {
                let x = f64::from(v);
                self.sums[i] += x;
                self.squares[i] += x * x;
            }
        }
        self.frames += 1;
        if self.frames < self.window {
            return false;
        }
        let n = f64::from(self.frames);
        // Two consecutive 50 ms windows above about -78 dBFS on either
        // channel. Subtract DC so a stuck sample is not mistaken for sound.
        let active = (0..2)
            .any(|i| self.squares[i] / n - (self.sums[i] / n).powi(2) >= 0.000125_f64.powi(2));
        self.frames = 0;
        self.sums = [0.; 2];
        self.squares = [0.; 2];
        let sustained = active && self.previous;
        self.previous = active;
        sustained
    }
}

pub(super) struct Watch {
    last_signal: Instant,
    ignore_until: Instant,
    warning: bool,
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self {
            last_signal: now,
            ignore_until: now + CUE_GUARD,
            warning: false,
        }
    }

    /// Only edges trigger UI work or a cue. Ignore brief speaker pickup
    /// from the start and warning sounds, without touching the recording.
    pub fn update(&mut self, now: Instant, signal: bool) -> Option<bool> {
        if signal && now >= self.ignore_until {
            self.last_signal = now;
        }
        let quiet = now.duration_since(self.last_signal) >= SILENCE;
        if self.warning == quiet {
            return None;
        }
        self.warning = quiet;
        if quiet {
            self.ignore_until = now + CUE_GUARD;
        }
        Some(quiet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_dc_noise_and_impulses_do_not_mask_a_muted_input() {
        let mut meter = Meter::new(48000);
        for i in 0..48000 {
            let tiny = if i % 2 == 0 { 0.00001 } else { -0.00001 };
            assert!(!meter.push([0.25, if i == 500 { 1. } else { tiny }]));
        }
        for _ in 0..48000 {
            assert!(!meter.push([0., f32::NAN]));
        }
        for i in 0..4800 {
            let v = if i % 2 == 0 { 0.0005 } else { -0.0005 };
            assert_eq!(meter.push([0., v]), i == 4799);
        }
    }

    #[test]
    fn warns_once_per_gap_even_without_callbacks_and_clears_on_signal() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        let mut tick = |ms, active| watch.update(start + Duration::from_millis(ms), active);
        assert_eq!(tick(300, true), None);
        assert_eq!(tick(4999, false), None);
        assert_eq!(tick(5000, false), Some(true));
        assert_eq!(tick(5400, true), None);
        assert_eq!(tick(15000, false), None);
        assert_eq!(tick(15100, true), Some(false));
        assert_eq!(tick(19800, true), None);
        assert_eq!(tick(21000, false), None);
        assert_eq!(tick(24800, false), Some(true));
    }
}
