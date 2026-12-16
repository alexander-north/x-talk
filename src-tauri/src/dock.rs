//! What the macOS Dock and Windows hearts show: recording, then processing, then a brief
//! confirmation once the queue finishes successfully. Pure state; `app.rs` applies it.
use std::time::Duration;

/// How long the confirmation stays. Delivery only copies to the clipboard, so nothing
/// tells us when the result is pasted; the mark simply expires.
pub const DONE_FOR: Duration = Duration::from_secs(3);
/// Interval between processing spinner frames.
pub const SPIN_EVERY: Duration = Duration::from_millis(220);
const SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    None,
    Recording,
    Processing,
    Done,
}
impl Badge {
    /// Dock badge text; `frame` selects the processing spinner position.
    pub fn label(self, frame: usize) -> Option<&'static str> {
        match self {
            Badge::None => None,
            Badge::Recording => Some("REC"),
            Badge::Processing => Some(SPINNER[frame % SPINNER.len()]),
            Badge::Done => Some("✓"),
        }
    }
}

#[derive(Debug, Default)]
pub struct Indicator {
    recording: bool,
    busy: bool,
    /// Token of the confirmation still due or showing.
    done: Option<u64>,
    tokens: u64,
}
impl Indicator {
    pub fn badge(&self) -> Badge {
        if self.recording {
            Badge::Recording
        } else if self.busy {
            Badge::Processing
        } else if self.done.is_some() {
            Badge::Done
        } else {
            Badge::None
        }
    }
    pub fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
        if recording {
            self.done = None;
        }
    }
    /// `busy` is whether work is queued, running or being admitted. Further work
    /// supersedes an earlier job's confirmation; the last job decides.
    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
        if busy {
            self.done = None;
        }
    }
    /// A job ended (not canceled). Returns a token to pass to [`Self::expire`] after
    /// [`DONE_FOR`] when it succeeded outside a recording.
    pub fn finished(&mut self, succeeded: bool) -> Option<u64> {
        self.done = (succeeded && !self.recording).then(|| {
            self.tokens += 1;
            self.tokens
        });
        self.done
    }
    /// Clears the confirmation unless a later job replaced it.
    pub fn expire(&mut self, token: u64) {
        if self.done == Some(token) {
            self.done = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_then_processing_then_brief_confirmation() {
        let mut dock = Indicator::default();
        assert_eq!(dock.badge(), Badge::None);
        // The capture reservation already counts as busy while recording.
        dock.set_recording(true);
        dock.set_busy(true);
        assert_eq!(dock.badge(), Badge::Recording);
        dock.set_recording(false);
        assert_eq!(dock.badge(), Badge::Processing);
        let token = dock.finished(true).expect("confirmation");
        assert_eq!(dock.badge(), Badge::Processing);
        dock.set_busy(false);
        assert_eq!(dock.badge(), Badge::Done);
        dock.expire(token);
        assert_eq!(dock.badge(), Badge::None);
    }

    #[test]
    fn failure_shows_no_confirmation() {
        let mut dock = Indicator::default();
        dock.set_busy(true);
        assert_eq!(dock.finished(false), None);
        dock.set_busy(false);
        assert_eq!(dock.badge(), Badge::None);
    }

    #[test]
    fn last_queued_job_decides() {
        let mut dock = Indicator::default();
        dock.set_busy(true);
        let first = dock.finished(true).unwrap();
        // Another job is still queued, so the first confirmation is dropped.
        dock.set_busy(true);
        assert_eq!(dock.badge(), Badge::Processing);
        assert_eq!(dock.finished(false), None);
        dock.set_busy(false);
        assert_eq!(dock.badge(), Badge::None);

        dock.set_busy(true);
        let second = dock.finished(true).unwrap();
        dock.set_busy(false);
        // A stale timer from the earlier job must not clear the newer mark.
        dock.expire(first);
        assert_eq!(dock.badge(), Badge::Done);
        dock.expire(second);
        assert_eq!(dock.badge(), Badge::None);
    }

    #[test]
    fn recording_replaces_confirmation() {
        let mut dock = Indicator::default();
        dock.set_busy(true);
        dock.finished(true);
        dock.set_busy(false);
        assert_eq!(dock.badge(), Badge::Done);
        dock.set_recording(true);
        assert_eq!(dock.badge(), Badge::Recording);
        dock.set_recording(false);
        assert_eq!(dock.badge(), Badge::None);
        // A job finishing under a new recording is not confirmed afterwards.
        dock.set_recording(true);
        assert_eq!(dock.finished(true), None);
    }

    #[test]
    fn labels() {
        assert_eq!(Badge::None.label(0), None);
        assert_eq!(Badge::Recording.label(3), Some("REC"));
        assert_eq!(Badge::Done.label(1), Some("✓"));
        assert_ne!(Badge::Processing.label(0), Badge::Processing.label(1));
        assert_eq!(Badge::Processing.label(0), Badge::Processing.label(4));
    }
}
