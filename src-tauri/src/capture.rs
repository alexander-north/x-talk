mod signal;
use crate::realtime::{LivePreview, LiveSession, StreamingProvider};
use crate::{domain::*, storage::Store};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_queue::ArrayQueue;
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
#[derive(Clone, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Serialize, Default)]
pub struct CaptureState {
    pub live: Option<LivePreview>,
    pub finalizing: bool,
    pub active: bool,
    pub mic_quiet: bool,
    pub started: Option<String>,
    pub error: Option<AppError>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Journal {
    id: String,
    snapshot: Snapshot,
    state: String,
    created: String,
    sample_rate: u32,
    channels: u16,
}
pub enum Action {
    Start {
        snapshot: Box<Snapshot>,
        device: Option<String>,
    },
    Stop,
    Cancel,
}
struct Request {
    action: Action,
    reply: std::sync::mpsc::SyncSender<Result<()>>,
}
#[derive(Clone)]
pub struct Capture {
    tx: std::sync::mpsc::Sender<Request>,
    pub state: Arc<std::sync::Mutex<CaptureState>>,
}
struct Session {
    signal: Arc<AtomicBool>,
    watch: signal::Watch,
    realtime: Option<LiveSession>,
    stream: Option<cpal::Stream>,
    samples: Arc<AtomicU64>,
    max_samples: u64,
    done: Arc<AtomicBool>,
    fault: Arc<AtomicU8>,
    writer: Option<std::thread::JoinHandle<Result<u64>>>,
    journal: Journal,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stream.take();
        self.done.store(true, Ordering::Release);
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}
struct Reservation {
    store: Store,
    id: String,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        let _ = self.store.release(&self.id);
    }
}
pub trait CaptureFeedback: Send + Sync {
    fn changed(&self);
    fn event(&self, event: &str);
    fn queued(&self);
    fn finalizing(&self) {}
    fn spectrum(&self, _bands: [f32; crate::spectrum::BANDS]) {}
}
impl Capture {
    pub fn devices() -> Result<Vec<Device>> {
        let host = cpal::default_host();
        let mut devices = Vec::new();
        for device in host
            .input_devices()
            .map_err(|_| AppError::input("Could not enumerate microphones."))?
        {
            let id = device
                .id()
                .map_err(|_| AppError::input("Microphone identifier unavailable."))?
                .to_string();
            let name = device
                .description()
                .map(|d| device_label(&d))
                .unwrap_or_else(|_| "Microphone".into());
            devices.push(Device { id, name });
        }
        Ok(devices)
    }
    pub fn new(
        store: Store,
        feedback: Arc<dyn CaptureFeedback>,
        streaming: Arc<dyn StreamingProvider>,
    ) -> Result<Self> {
        recover(&store)?;
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let state = Arc::new(std::sync::Mutex::new(CaptureState::default()));
        let shared = state.clone();
        let spectrum = Arc::new(std::sync::Mutex::new([0.; crate::spectrum::BANDS]));
        std::thread::Builder::new()
            .name("capture-controller".into())
            .spawn(move || {
                let mut session: Option<Session> = None;
                let mut last_spectrum = Instant::now();
                loop {
                    match if session.is_some() {
                        rx.recv_timeout(Duration::from_millis(20))
                    } else {
                        rx.recv()
                            .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
                    } {
                        Ok(req) => {
                            let result = match req.action {
                                Action::Start { snapshot, device } => {
                                    if session.is_some() {
                                        Ok(())
                                    } else {
                                        start(
                                            &store,
                                            *snapshot,
                                            device,
                                            spectrum.clone(),
                                            streaming.clone(),
                                            shared.clone(),
                                            feedback.clone(),
                                        )
                                        .map(|s| {
                                            if let Ok(mut state) = shared.lock() {
                                                state.active = true;
                                                state.started = Some(now());
                                                state.error = None;
                                            }
                                            session = Some(s);
                                            feedback.event("started");
                                        })
                                    }
                                }
                                Action::Stop => {
                                    if let Some(s) = session.take() {
                                        finish(&store, s, false, feedback.as_ref())
                                    } else {
                                        Ok(())
                                    }
                                }
                                Action::Cancel => {
                                    if let Some(s) = session.take() {
                                        finish(&store, s, true, feedback.as_ref())
                                    } else {
                                        Ok(())
                                    }
                                }
                            };
                            if let Ok(mut state) = shared.lock() {
                                state.active = session.is_some();
                                if !state.active {
                                    state.mic_quiet = false;
                                    state.started = None;
                                    state.live = None;
                                    state.finalizing = false;
                                }
                                if let Err(e) = &result {
                                    state.error = Some(e.clone());
                                }
                            }
                            if session.is_none() {
                                if let Ok(mut bands) = spectrum.lock() {
                                    *bands = [0.; crate::spectrum::BANDS];
                                }
                                feedback.spectrum([0.; crate::spectrum::BANDS]);
                                feedback.event("idle");
                            }
                            feedback.changed();
                            let _ = req.reply.send(result);
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(_) => break,
                    }
                    if session.is_some() && last_spectrum.elapsed() >= Duration::from_millis(50) {
                        if let Ok(bands) = spectrum.try_lock() {
                            feedback.spectrum(*bands);
                        }
                        last_spectrum = Instant::now();
                    }
                    if session.as_ref().is_some_and(|s| {
                        s.fault.load(Ordering::Acquire) != 0
                            || s.samples.load(Ordering::Acquire) >= s.max_samples
                    }) {
                        if let Some(s) = session.take() {
                            if let Ok(mut state) = shared.lock() {
                                state.finalizing = true;
                            }
                            let result = finish(&store, s, false, feedback.as_ref());
                            if let Ok(mut state) = shared.lock() {
                                state.active = false;
                                state.mic_quiet = false;
                                state.started = None;
                                state.live = None;
                                state.finalizing = false;
                                state.error = result.as_ref().err().cloned();
                            }
                            feedback.event("idle");
                            if result.is_err() {
                                feedback.event("interrupted");
                            }
                            feedback.changed();
                        }
                    } else if let Some(s) = &mut session {
                        let signal = s.signal.swap(false, Ordering::Relaxed);
                        if let Some(quiet) = s.watch.update(Instant::now(), signal) {
                            if let Ok(mut state) = shared.lock() {
                                state.mic_quiet = quiet;
                            }
                            feedback.event(if quiet { "mic_quiet" } else { "mic_restored" });
                            feedback.changed();
                        }
                    }
                }
            })?;
        Ok(Self { tx, state })
    }
    pub fn action(&self, action: Action) -> Result<()> {
        let name = match &action {
            Action::Start { .. } => "start",
            Action::Stop => "stop",
            Action::Cancel => "cancel",
        };
        let started = Instant::now();
        tracing::info!(action = name, "capture_action_requested");
        let result: Result<()> = (|| {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            self.tx
                .send(Request { action, reply: tx })
                .map_err(|_| AppError::input("Capture controller stopped."))?;
            rx.recv()
                .map_err(|_| AppError::input("Capture controller stopped."))?
        })();
        match &result {
            Ok(()) => tracing::info!(
                action = name,
                duration_ms = started.elapsed().as_millis() as u64,
                "capture_action_completed"
            ),
            Err(e) => tracing::error!(
                action = name,
                stage = e.stage,
                category = e.category,
                duration_ms = started.elapsed().as_millis() as u64,
                "capture_action_failed"
            ),
        }
        result
    }
}

fn journal_path(store: &Store, id: &str) -> PathBuf {
    store.root.join("audio").join(format!("{id}.journal"))
}
fn save_journal(store: &Store, j: &Journal) -> Result<()> {
    let started = Instant::now();
    let result =
        crate::storage::publish_journal(&journal_path(store, &j.id), &serde_json::to_vec(j)?);
    tracing::info!(
        capture_id = j.id,
        state = j.state,
        duration_ms = started.elapsed().as_millis() as u64,
        success = result.is_ok(),
        "capture_journal_saved"
    );
    result
}

// Publish both channels together. A consumer can see an empty queue at any
// time, including halfway through a microphone callback.
type Frame = [f32; 2];
const BUFFER_SECONDS: usize = 8;

fn enqueue<T: cpal::SizedSample>(
    queue: &ArrayQueue<Frame>,
    data: &[T],
    channels: usize,
    fault: &AtomicU8,
) -> u64
where
    f32: cpal::FromSample<T>,
{
    use cpal::Sample;
    let mut accepted = 0;
    let mut frames = data.chunks_exact(channels);
    for samples in &mut frames {
        let mut frame = [0.; 2];
        for (dst, src) in frame.iter_mut().zip(samples) {
            *dst = f32::from_sample(*src);
        }
        if queue.push(frame).is_err() {
            fault.store(1, Ordering::Release);
            return accepted;
        }
        accepted += channels as u64;
    }
    if !frames.remainder().is_empty() {
        fault.store(2, Ordering::Release);
    }
    accepted
}

fn wav_error(id: &str, operation: &str, error: hound::Error) -> AppError {
    let category = match error {
        hound::Error::IoError(e) => {
            tracing::error!(capture_id = id, operation, kind = ?e.kind(), os_error = e.raw_os_error(), "capture_wav_io_failed");
            return AppError::new(
                "capture",
                "disk_write",
                "Could not write recording. Check disk space and file access.",
            );
        }
        hound::Error::UnfinishedSample => "incomplete_frame",
        hound::Error::FormatError(_) => "format",
        hound::Error::TooWide => "too_wide",
        hound::Error::Unsupported => "unsupported",
        hound::Error::InvalidSampleFormat => "sample_format",
    };
    tracing::error!(capture_id = id, operation, category, "capture_wav_failed");
    AppError::new("capture", category, "Could not write WAV audio.")
}

fn start(
    store: &Store,
    snapshot: Snapshot,
    selected: Option<String>,
    spectrum: Arc<std::sync::Mutex<[f32; crate::spectrum::BANDS]>>,
    streaming: Arc<dyn StreamingProvider>,
    state: Arc<std::sync::Mutex<CaptureState>>,
    feedback: Arc<dyn CaptureFeedback>,
) -> Result<Session> {
    let realtime = snapshot.transcription_mode == TranscriptionMode::Realtime;
    if realtime {
        validate_realtime(&snapshot.transcription)?;
    }
    ensure_microphone_access()?;
    let host = cpal::default_host();
    let device = if let Some(selected) = selected {
        let identifier = selected.parse().map_err(|_| {
            AppError::input(
                "Selected microphone identifier is invalid. Choose the microphone again.",
            )
        })?;
        host.device_by_id(&identifier).ok_or_else(|| {
            AppError::input(
                "Selected microphone is unavailable. Choose it again or use system default.",
            )
        })?
    } else {
        host.default_input_device()
            .ok_or_else(|| AppError::input("No default microphone is available."))?
    };
    let default = device
        .default_input_config()
        .map_err(|_| AppError::input("Microphone format could not be opened."))?;
    let config = if default.channels() <= 2
        && default.sample_rate() <= 96000
        && (!realtime || crate::realtime::supported_rate(default.sample_rate()))
        && matches!(
            default.sample_format(),
            cpal::SampleFormat::F32 | cpal::SampleFormat::I16 | cpal::SampleFormat::U16
        ) {
        default
    } else {
        device
            .supported_input_configs()
            .map_err(|_| AppError::input("Microphone formats unavailable."))?
            .find(|c| {
                c.channels() <= 2
                    && c.min_sample_rate() <= 48000
                    && c.max_sample_rate() >= 48000
                    && matches!(
                        c.sample_format(),
                        cpal::SampleFormat::F32 | cpal::SampleFormat::I16 | cpal::SampleFormat::U16
                    )
            })
            .map(|c| c.with_sample_rate(48000))
            .ok_or_else(|| {
                AppError::input("Microphone needs mono/stereo PCM at 96 kHz or below.")
            })?
    };
    let id = id();
    store.reserve(&id)?;
    let result = (|| {
        if fs2::available_space(store.root.as_path())? < 128 * 1024 * 1024 {
            return Err(AppError::input(
                "At least 128 MiB free space is required to start recording.",
            ));
        }
        let journal = Journal {
            id: id.clone(),
            snapshot,
            state: "recording".into(),
            created: now(),
            sample_rate: config.sample_rate(),
            channels: config.channels(),
        };
        save_journal(store, &journal)?;
        let path = store.root.join("audio").join(format!("{id}.wav.part"));
        let spec = hound::WavSpec {
            channels: config.channels(),
            sample_rate: config.sample_rate(),
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let started = Instant::now();
        let writer =
            hound::WavWriter::create(&path, spec).map_err(|e| wav_error(&id, "create", e))?;
        tracing::info!(
            capture_id = id,
            duration_ms = started.elapsed().as_millis() as u64,
            "capture_wav_created"
        );
        let channels = usize::from(config.channels());
        let queue = Arc::new(ArrayQueue::<Frame>::new(
            config.sample_rate() as usize * BUFFER_SECONDS,
        ));
        let done = Arc::new(AtomicBool::new(false));
        let fault = Arc::new(AtomicU8::new(0));
        let samples = Arc::new(AtomicU64::new(0));
        let ready = Arc::new(AtomicBool::new(false));
        let max_samples = config.sample_rate() as u64
            * config.channels() as u64
            * recording_limit_seconds(
                journal.snapshot.transcription_mode,
                &journal.snapshot.transcription,
            );
        let stream_config: cpal::StreamConfig = config.clone().into();
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(
                &device,
                &stream_config,
                queue.clone(),
                fault.clone(),
                samples.clone(),
                ready.clone(),
                max_samples,
            ),
            cpal::SampleFormat::I16 => build::<i16>(
                &device,
                &stream_config,
                queue.clone(),
                fault.clone(),
                samples.clone(),
                ready.clone(),
                max_samples,
            ),
            cpal::SampleFormat::U16 => build::<u16>(
                &device,
                &stream_config,
                queue.clone(),
                fault.clone(),
                samples.clone(),
                ready.clone(),
                max_samples,
            ),
            _ => unreachable!(),
        }?;
        let (live, mut audio_feed) = if realtime {
            if let Ok(mut state) = state.lock() {
                state.live = Some(LivePreview {
                    status: "connecting".into(),
                    ..Default::default()
                });
            }
            let preview = Arc::new(move |value: LivePreview| {
                if let Ok(mut state) = state.lock() {
                    state.live = Some(value);
                }
                feedback.changed();
            });
            let (live, feed) = LiveSession::start(
                streaming,
                config.sample_rate(),
                config.channels(),
                journal.snapshot.transcription.clone(),
                preview,
            )?;
            (Some(live), Some(feed))
        } else {
            (None, None)
        };
        let stop = done.clone();
        let error = fault.clone();
        let mut analyzer = crate::spectrum::Spectrum::new(config.sample_rate(), config.channels());
        let signal = Arc::new(AtomicBool::new(false));
        let activity = signal.clone();
        let mut meter = signal::Meter::new(config.sample_rate());
        #[cfg(feature = "test-providers")]
        let fixture = crate::test_support::feedback_fixture().then_some(config.sample_rate());
        let writer_id = id.clone();
        let handle = std::thread::Builder::new()
            .name("wav-writer".into())
            .spawn(move || {
                let mut writer = writer;
                let mut count = 0u64;
                let mut last = Instant::now();
                let failure = |operation, e| {
                    error.store(3, Ordering::Release);
                    wav_error(&writer_id, operation, e)
                };
                loop {
                    // After observing Stop, drain once more with the producer gone.
                    let stopping = stop.load(Ordering::Acquire);
                    let drain = Instant::now();
                    while let Some(frame) = queue.pop() {
                        #[cfg(feature = "test-providers")]
                        let frame = match fixture {
                            Some(rate) => {
                                crate::test_support::feedback_frame(count / channels as u64, rate)
                            }
                            None => frame,
                        };
                        if meter.push(frame) {
                            activity.store(true, Ordering::Relaxed);
                        }
                        for &v in &frame[..channels] {
                            writer.write_sample(v).map_err(|e| failure("write", e))?;
                            count += 1;
                            if let Some(feed) = audio_feed.as_mut() {
                                feed.push(v);
                            }
                            if let Some(next) = analyzer.push(v) {
                                if let Ok(mut bands) = spectrum.try_lock() {
                                    *bands = next;
                                }
                            }
                        }
                    }
                    if drain.elapsed() >= Duration::from_millis(250) {
                        tracing::warn!(
                            capture_id = writer_id,
                            duration_ms = drain.elapsed().as_millis() as u64,
                            "capture_slow_drain"
                        );
                    }
                    if stopping {
                        break;
                    }
                    if last.elapsed() >= Duration::from_secs(1) {
                        let started = Instant::now();
                        let result = writer.flush();
                        if result.is_err() || started.elapsed() >= Duration::from_millis(250) {
                            tracing::warn!(
                                capture_id = writer_id,
                                duration_ms = started.elapsed().as_millis() as u64,
                                queued_frames = queue.len(),
                                "capture_checkpoint"
                            );
                        }
                        result.map_err(|e| failure("checkpoint", e))?;
                        last = Instant::now();
                    }
                    std::thread::park_timeout(Duration::from_millis(5));
                }
                if let Some(feed) = audio_feed.as_mut() {
                    feed.flush();
                }
                drop(audio_feed);
                let started = Instant::now();
                writer.finalize().map_err(|e| failure("finalize", e))?;
                tracing::info!(
                    capture_id = writer_id,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "capture_wav_finalized"
                );
                Ok(count)
            })?;
        let mut s = Session {
            signal,
            watch: signal::Watch::new(Instant::now()),
            realtime: live,
            stream: Some(stream),
            samples,
            max_samples,
            done,
            fault,
            writer: Some(handle),
            journal,
        };
        if s.stream.as_ref().unwrap().play().is_err() {
            s.stream.take();
            s.done.store(true, Ordering::Release);
            if let Some(w) = s.writer.take() {
                let _ = w.join();
            }
            return Err(AppError::input(MICROPHONE_START_FAILED));
        }
        let timeout = Instant::now();
        while !ready.load(Ordering::Acquire) {
            if timeout.elapsed() > Duration::from_secs(5) || s.fault.load(Ordering::Acquire) != 0 {
                s.stream.take();
                s.done.store(true, Ordering::Release);
                if let Some(w) = s.writer.take() {
                    let _ = w.join();
                }
                return Err(AppError::input(MICROPHONE_SILENT));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        s.watch = signal::Watch::new(Instant::now());
        Ok(s)
    })();
    if result.is_err() {
        let _ = store.release(&id);
        let _ = std::fs::remove_file(store.root.join("audio").join(format!("{id}.wav.part")));
        let _ = std::fs::remove_file(journal_path(store, &id));
    }
    result
}
#[cfg(not(target_os = "macos"))]
const MICROPHONE_START_FAILED: &str =
    "Microphone could not start. Check Windows microphone privacy settings.";
#[cfg(not(target_os = "macos"))]
const MICROPHONE_SILENT: &str = "Microphone did not deliver audio. Check the selected device and Windows microphone permissions.";
#[cfg(target_os = "macos")]
const MICROPHONE_START_FAILED: &str =
    "Microphone could not start. Check System Settings > Privacy & Security > Microphone.";
#[cfg(target_os = "macos")]
const MICROPHONE_SILENT: &str = "Microphone did not deliver audio. Check the selected device and System Settings > Privacy & Security > Microphone.";
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MICROPHONE_DENIED: &str = "x-talk is not allowed to use the microphone. Turn on x-talk in System Settings > Privacy & Security > Microphone, then start recording again.";
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MICROPHONE_REQUESTED: &str =
    "Allow microphone access for x-talk in the macOS prompt, then start recording again.";

/// Microphone permission as reported by the OS, before any input stream is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicrophoneAccess {
    Granted,
    Denied,
    /// The user has not been asked yet (macOS TCC).
    Undetermined,
}
/// Map a permission state to the capture start decision. macOS does not fail a denied
/// input stream: CoreAudio delivers silence, so a denied or still-undecided permission
/// must stop capture before it records an empty original.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn access_decision(access: MicrophoneAccess, request: impl FnOnce()) -> Result<()> {
    match access {
        MicrophoneAccess::Granted => Ok(()),
        MicrophoneAccess::Denied => Err(AppError::new("capture", "permission", MICROPHONE_DENIED)),
        MicrophoneAccess::Undetermined => {
            request();
            Err(AppError::new("capture", "permission", MICROPHONE_REQUESTED))
        }
    }
}
/// Fail fast with an actionable message when the OS will not deliver microphone audio.
/// On macOS an undetermined permission triggers the system prompt and returns an error,
/// so the user retries once they have answered it. Elsewhere this always succeeds:
/// Windows reports privacy denial through the stream itself.
/// Dictation and meeting capture share this gate.
pub fn ensure_microphone_access() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let access = macos::microphone_access();
        tracing::info!(?access, "microphone_access_checked");
        access_decision(access, macos::request_microphone_access)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}
#[cfg(target_os = "macos")]
pub(crate) use macos::{microphone_access, request_microphone_access};
#[cfg(target_os = "macos")]
mod macos {
    use super::MicrophoneAccess;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_avf_audio::{AVAudioApplication, AVAudioApplicationRecordPermission};
    /// AVAudioApplication (AVFAudio, macOS 14+) reports the TCC microphone state.
    pub(crate) fn microphone_access() -> MicrophoneAccess {
        // SAFETY: class method returning the process-wide singleton; recordPermission is a
        // read-only property getter.
        let permission = unsafe { AVAudioApplication::sharedInstance().recordPermission() };
        if permission == AVAudioApplicationRecordPermission::Granted {
            MicrophoneAccess::Granted
        } else if permission == AVAudioApplicationRecordPermission::Denied {
            MicrophoneAccess::Denied
        } else {
            MicrophoneAccess::Undetermined
        }
    }
    /// Show the system microphone prompt without waiting for the answer.
    pub(crate) fn request_microphone_access() {
        let handler = RcBlock::new(|granted: Bool| {
            tracing::info!(granted = granted.as_bool(), "microphone_access_answered");
        });
        // SAFETY: the block is retained by the callee for as long as it needs it and may be
        // called on any thread; it only logs.
        unsafe { AVAudioApplication::requestRecordPermissionWithCompletionHandler(&handler) };
    }
}
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Arc<ArrayQueue<Frame>>,
    fault: Arc<AtomicU8>,
    samples: Arc<AtomicU64>,
    ready: Arc<AtomicBool>,
    max: u64,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = usize::from(config.channels);
    let errors = fault.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                if fault.load(Ordering::Acquire) != 0 {
                    return;
                }
                let previous = samples.load(Ordering::Relaxed);
                let take = (max.saturating_sub(previous) as usize).min(data.len());
                let accepted = enqueue(&queue, &data[..take], channels, &fault);
                samples.fetch_add(accepted, Ordering::Relaxed);
                ready.store(true, Ordering::Release);
            },
            move |_| {
                errors.store(2, Ordering::Release);
            },
            None,
        )
        .map_err(|_| AppError::input("Microphone input stream could not be opened."))
}
fn finish(
    store: &Store,
    mut s: Session,
    cancel: bool,
    feedback: &dyn CaptureFeedback,
) -> Result<()> {
    tracing::info!(
        capture_id = s.journal.id,
        discard = cancel,
        "capture_finish_started"
    );
    let _reservation = Reservation {
        store: store.clone(),
        id: s.journal.id.clone(),
    };
    if cancel {
        s.realtime.take();
        s.journal.state = "canceled".into();
        save_journal(store, &s.journal)?;
    }
    tracing::info!(capture_id = s.journal.id, "capture_stream_stop_started");
    drop(s.stream.take());
    let stopped = Instant::now();
    tracing::info!(capture_id = s.journal.id, "capture_stream_stop_completed");
    // Drain the final frames immediately, in parallel with Stop feedback.
    s.done.store(true, Ordering::Release);
    if let Some(writer) = &s.writer {
        writer.thread().unpark();
    }
    if !cancel {
        feedback.finalizing();
        feedback.event("stopped");
    }
    tracing::info!(capture_id = s.journal.id, "capture_writer_join_started");
    let written = s
        .writer
        .take()
        .ok_or_else(|| AppError::input("Audio writer unavailable."))?
        .join()
        .map_err(|_| AppError::new("capture", "writer", "Audio writer stopped unexpectedly."))?;
    tracing::info!(capture_id = s.journal.id, "capture_writer_join_completed");
    let part = store
        .root
        .join("audio")
        .join(format!("{}.wav.part", s.journal.id));
    let relative = format!("audio/{}.wav", s.journal.id);
    let path = store.path(&relative)?;
    if cancel {
        let _ = store.release(&s.journal.id);
        if part.exists() {
            std::fs::remove_file(part)?;
        }
        std::fs::remove_file(journal_path(store, &s.journal.id))?;
        feedback.event("canceled");
        return Ok(());
    }
    let fault = s.fault.load(Ordering::Acquire);
    tracing::info!(capture_id = s.journal.id, fault, "capture_writer_result");
    if fault != 0 || written.is_err() {
        let _ = store.release(&s.journal.id);
        let frames = repair_wav(&part, s.journal.channels)?;
        std::fs::rename(&part, &path)?;
        let mut e = Entry::new(
            s.journal.id.clone(),
            "microphone",
            "Interrupted recording".into(),
            Some(relative),
            frames as f64 / f64::from(s.journal.sample_rate),
            path.metadata()?.len(),
        );
        e.subtitle =
            "Capture was interrupted. Review the original before retrying transcription.".into();
        store.interrupted_entry(e)?;
        std::fs::remove_file(journal_path(store, &s.journal.id))?;
        let category = match (fault, written) {
            (1, _) => "buffer_overflow",
            (_, Err(e)) => return Err(e),
            _ => "interrupted",
        };
        return Err(AppError::new(
            "capture",
            category,
            "Recording interrupted. Recoverable audio is saved. Review it before retrying.",
        ));
    }
    let count = written?;
    if count == 0 {
        store.release(&s.journal.id)?;
        let _ = std::fs::remove_file(part);
        let _ = std::fs::remove_file(journal_path(store, &s.journal.id));
        return Err(AppError::input("Recording contained no audio samples."));
    }
    tracing::info!(capture_id = s.journal.id, "capture_audio_commit_started");
    std::fs::rename(part, &path)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .sync_all()?;
    tracing::info!(capture_id = s.journal.id, "capture_audio_commit_completed");
    s.journal.state = "finalized".into();
    save_journal(store, &s.journal)?;
    let duration = count as f64 / (s.journal.sample_rate as f64 * s.journal.channels as f64);
    let title = chrono::Local::now()
        .format("%b %e, %Y · %I:%M %p")
        .to_string();
    let entry = Entry::new(
        s.journal.id.clone(),
        "microphone",
        title,
        Some(relative),
        duration,
        path.metadata()?.len(),
    );
    let mut job = Job::new(
        entry.id.clone(),
        "initial",
        s.journal.snapshot.clone(),
        true,
    );
    job.realtime = s.realtime.take().map(|live| {
        let started = Instant::now();
        let result = live.finish(stopped);
        tracing::info!(
            capture_id = s.journal.id,
            duration_ms = started.elapsed().as_millis() as u64,
            "capture_live_finished"
        );
        result
    });
    // Preserve the confirmed outcome if admission is interrupted after Stop.
    if job.realtime.is_some() {
        let started = Instant::now();
        store.stage_admission(&entry, &job)?;
        tracing::info!(
            capture_id = s.journal.id,
            duration_ms = started.elapsed().as_millis() as u64,
            "capture_admission_staged"
        );
    }
    tracing::info!(
        capture_id = s.journal.id,
        samples = count,
        "capture_admission_started"
    );
    store.admit(entry, job, Some(s.journal.id.clone()))?;
    store.finish_admission(&s.journal.id)?;
    tracing::info!(capture_id = s.journal.id, "capture_admission_completed");
    std::fs::remove_file(journal_path(store, &s.journal.id))?;
    feedback.queued();
    Ok(())
}
fn repair_wav(path: &Path, channels: u16) -> Result<u64> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    let len = f.metadata()?.len();
    if len < 44 {
        return Err(AppError::input(
            "Interrupted recording has no recoverable audio.",
        ));
    }
    let mut header = [0u8; 12];
    f.read_exact(&mut header)?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err(AppError::input("Interrupted recording header is invalid."));
    }
    let mut pos = 12u64;
    loop {
        if pos + 8 > len {
            return Err(AppError::input("Recording data chunk is missing."));
        }
        f.seek(std::io::SeekFrom::Start(pos))?;
        let mut chunk = [0u8; 8];
        f.read_exact(&mut chunk)?;
        let size = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u64;
        if &chunk[..4] == b"data" {
            let block = 4 * u64::from(channels);
            let frames = (len - pos - 8) / block;
            let bytes = frames * block;
            // Exclude any torn trailing frame without destroying recovery data.
            f.seek(std::io::SeekFrom::Start(pos + 4))?;
            f.write_all(&(bytes as u32).to_le_bytes())?;
            f.seek(std::io::SeekFrom::Start(4))?;
            f.write_all(&((pos + bytes) as u32).to_le_bytes())?;
            f.sync_all()?;
            return Ok(frames);
        }
        pos += 8 + size + (size % 2);
    }
}
fn recover_journal(store: &Store, path: &Path, identifier: &str) -> Result<()> {
    let j: Journal = serde_json::from_slice(&std::fs::read(path)?)?;
    valid_id(&j.id)?;
    if j.id != identifier
        || j.sample_rate == 0
        || !matches!(j.channels, 1 | 2)
        || !["recording", "finalized", "canceled"].contains(&j.state.as_str())
    {
        return Err(AppError::input("Recording recovery metadata is invalid."));
    }
    let part = store.root.join("audio").join(format!("{}.wav.part", j.id));
    let relative = format!("audio/{}.wav", j.id);
    let original = store.path(&relative)?;
    if store.entry(&j.id).is_ok() {
        std::fs::remove_file(path)?;
        return Ok(());
    }
    if j.state == "canceled" {
        for p in [&part, &original] {
            if p.exists() {
                std::fs::remove_file(p)?;
            }
        }
        std::fs::remove_file(path)?;
        return Ok(());
    }
    if part.exists() {
        repair_wav(&part, j.channels)?;
        std::fs::rename(&part, &original)?;
    }
    if original.exists() {
        let wav = hound::WavReader::open(&original)
            .map_err(|_| AppError::input("Interrupted recording could not be recovered."))?;
        let duration = wav.duration() as f64 / wav.spec().sample_rate as f64;
        let mut e = Entry::new(
            j.id,
            "microphone",
            "Interrupted recording".into(),
            Some(relative),
            duration,
            original.metadata()?.len(),
        );
        e.created = j.created;
        e.subtitle = "Recovered after an interrupted capture. Retry transcription manually.".into();
        store.interrupted_entry(e)?;
    }
    std::fs::remove_file(path)?;
    Ok(())
}
pub fn recover(store: &Store) -> Result<()> {
    let mut paths = std::fs::read_dir(store.root.join("audio"))?
        .map(|item| item.map(|item| item.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    // An unpublished update may contain cancellation intent. Do not recover the older
    // version automatically when an interrupted update leaves that intent uncertain.
    paths.sort_by_key(|path| !path.to_string_lossy().ends_with(".journal.new"));
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some(identifier) = name
            .strip_suffix(".journal")
            .or_else(|| name.strip_suffix(".journal.new"))
        else {
            continue;
        };
        if !path.exists() {
            continue;
        }
        if name.ends_with(".journal.new") {
            let published = path.with_extension("");
            if published.exists() {
                store.quarantine(&path);
                store.quarantine(&published);
                continue;
            }
        }
        if valid_id(identifier).is_err() || recover_journal(store, &path, identifier).is_err() {
            store.quarantine(&path);
        }
    }
    for item in std::fs::read_dir(store.root.join("tmp"))? {
        let path = item?.path();
        let result = if path.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        if result.is_err() {
            store.warn_recovery();
        }
    }
    Ok(())
}
pub struct PlaybackControl {
    pub paused: AtomicBool,
    pub position_us: AtomicU64,
}
impl PlaybackControl {
    pub fn new(start: f64, paused: bool) -> Self {
        Self {
            paused: AtomicBool::new(paused),
            position_us: AtomicU64::new((start * 1_000_000.) as u64),
        }
    }
    pub fn position(&self) -> f64 {
        self.position_us.load(Ordering::Acquire) as f64 / 1_000_000.
    }
}
pub async fn play(
    media: &crate::media::Ffmpeg,
    path: &Path,
    stop: Arc<AtomicBool>,
    control: Arc<PlaybackControl>,
    start: f64,
) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let samples = Arc::new(ArrayQueue::<f32>::new(48000 * 2 * 2));
    let finished = Arc::new(AtomicBool::new(false));
    struct Completion(Arc<AtomicBool>);
    impl Drop for Completion {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let _completion = Completion(finished.clone());
    let fault = Arc::new(AtomicBool::new(false));
    let queue = samples.clone();
    let completed = finished.clone();
    let canceled = stop.clone();
    let failed = fault.clone();
    let controls = control.clone();
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let playback = tokio::task::spawn_blocking(move || {
        let result: Result<(cpal::Stream, u32, u16)> = (|| {
            let device = cpal::default_host()
                .default_output_device()
                .ok_or_else(|| AppError::input("No output device is available."))?;
            let default = device
                .default_output_config()
                .map_err(|_| AppError::input("Output device format unavailable."))?;
            let config = if default.channels() <= 2
                && default.sample_rate() <= 96000
                && matches!(
                    default.sample_format(),
                    cpal::SampleFormat::F32 | cpal::SampleFormat::I16 | cpal::SampleFormat::U16
                ) {
                default
            } else {
                device
                    .supported_output_configs()
                    .map_err(|_| AppError::input("Output device formats unavailable."))?
                    .find(|c| {
                        c.channels() <= 2
                            && c.min_sample_rate() <= 48000
                            && c.max_sample_rate() >= 48000
                            && matches!(
                                c.sample_format(),
                                cpal::SampleFormat::F32
                                    | cpal::SampleFormat::I16
                                    | cpal::SampleFormat::U16
                            )
                    })
                    .map(|c| c.with_sample_rate(48000))
                    .ok_or_else(|| {
                        AppError::input("Output device has no supported mono/stereo PCM format.")
                    })?
            };
            let stream_config: cpal::StreamConfig = config.clone().into();
            let stream = match config.sample_format() {
                cpal::SampleFormat::F32 => output::<f32>(
                    &device,
                    &stream_config,
                    queue.clone(),
                    failed.clone(),
                    controls.clone(),
                ),
                cpal::SampleFormat::I16 => output::<i16>(
                    &device,
                    &stream_config,
                    queue.clone(),
                    failed.clone(),
                    controls.clone(),
                ),
                cpal::SampleFormat::U16 => output::<u16>(
                    &device,
                    &stream_config,
                    queue.clone(),
                    failed.clone(),
                    controls.clone(),
                ),
                _ => unreachable!(),
            }?;
            stream
                .play()
                .map_err(|_| AppError::input("Output device could not start."))?;
            Ok((stream, config.sample_rate(), config.channels()))
        })();
        match result {
            Ok((stream, rate, channels)) => {
                let _ = ready_tx.send(Ok((rate, channels)));
                while !(canceled.load(Ordering::Acquire)
                    || failed.load(Ordering::Acquire)
                    || (completed.load(Ordering::Acquire) && queue.is_empty()))
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        }
    });
    let (rate, channels) = ready_rx
        .await
        .map_err(|_| AppError::input("Playback worker stopped."))??;
    let mut child = media
        .decode_playback_at(path, rate, channels, start)
        .await?;
    // Supervise the decoder (job object on Windows, exit-time kill registry on Unix).
    let guard = crate::media::ChildJob::attach(&child)?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::input("Playback decoder unavailable."))?;
    let mut buffer = [0u8; 8192];
    let mut carry = Vec::<u8>::with_capacity(8196);
    let result=async{
loop{
if stop.load(Ordering::Acquire)||fault.load(Ordering::Acquire){
break;
}
let n=tokio::select!{
r=stdout.read(&mut buffer)=>r?,_=tokio::time::sleep(Duration::from_millis(50))=>continue}
;
if n==0{
break;
}
carry.extend_from_slice(&buffer[..n]);
let count=carry.len()/4*4;
for bytes in carry[..count].chunks_exact(4){
let v=f32::from_le_bytes(bytes.try_into().unwrap());
while samples.push(v).is_err(){
if stop.load(Ordering::Acquire)||fault.load(Ordering::Acquire){
break;
}
tokio::time::sleep(Duration::from_millis(2)).await;
}
if stop.load(Ordering::Acquire)||fault.load(Ordering::Acquire){
break;
}
}
carry.drain(..count);
}
if stop.load(Ordering::Acquire)||fault.load(Ordering::Acquire){
let _=child.kill().await;
}
let status=child.wait().await?;
// Reaped: release the pid before anything else can reuse it.
drop(guard);
if !status.success()&&!stop.load(Ordering::Acquire){
return Err(AppError::input("Original audio could not be played."));
}
Ok(())}
.await;
    finished.store(true, Ordering::Release);
    let _ = playback.await;
    if fault.load(Ordering::Acquire) {
        return Err(AppError::input("Playback device disconnected."));
    }
    result
}
fn output<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Arc<ArrayQueue<f32>>,
    fault: Arc<AtomicBool>,
    control: Arc<PlaybackControl>,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let samples_per_second = config.sample_rate as u64 * config.channels as u64;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let paused = control.paused.load(Ordering::Acquire);
                let mut consumed = 0;
                for sample in data {
                    let value = if paused { None } else { queue.pop() };
                    if value.is_some() {
                        consumed += 1;
                    }
                    *sample = T::from_sample(value.unwrap_or(0.));
                }
                control
                    .position_us
                    .fetch_add(consumed * 1_000_000 / samples_per_second, Ordering::Release);
            },
            move |_| {
                fault.store(true, Ordering::Release);
            },
            None,
        )
        .map_err(|_| AppError::input("Could not open the audio output device."))
}

/// WASAPI exposes the full Windows FriendlyName in extended metadata.
pub fn device_label(description: &cpal::DeviceDescription) -> String {
    if let Some(full) = description
        .extended()
        .iter()
        .find(|line| !line.trim().is_empty())
    {
        return full.clone();
    }
    match description
        .driver()
        .filter(|driver| *driver != description.name())
    {
        Some(driver) => format!("{} ({driver})", description.name()),
        None => description.name().to_owned(),
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[test]
    fn stereo_checkpoint_and_repair_require_complete_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stereo.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        let queue = ArrayQueue::new(1);
        let fault = AtomicU8::new(0);
        assert_eq!(enqueue(&queue, &[0.25f32, -0.25, 0.5, -0.5], 2, &fault), 2);
        assert_eq!(fault.load(Ordering::Acquire), 1);
        let frame = queue.pop().unwrap();
        assert_eq!(frame, [0.25, -0.25]);
        for v in frame {
            writer.write_sample(v).unwrap();
        }
        writer.flush().unwrap();
        // Reproduce the previous per-sample checkpoint race without a disk fault.
        writer.write_sample(0.5f32).unwrap();
        let e = writer.flush().unwrap_err();
        assert_eq!(
            wav_error("test", "checkpoint", e).category,
            "incomplete_frame"
        );
        drop(writer);
        assert_eq!(repair_wav(&path, 2).unwrap(), 1);
        let mut wav = hound::WavReader::open(path).unwrap();
        assert_eq!(wav.duration(), 1);
        assert_eq!(
            wav.samples::<f32>()
                .collect::<hound::Result<Vec<_>>>()
                .unwrap(),
            frame
        );
    }

    #[test]
    fn stalled_writer_keeps_several_seconds_of_ordered_mono_audio() {
        let queue = ArrayQueue::new(48000 * BUFFER_SECONDS);
        let fault = AtomicU8::new(0);
        let data: Vec<f32> = (0..48000 * 6).map(|i| (i % 97) as f32 / 97.).collect();
        assert_eq!(enqueue(&queue, &data, 1, &fault), data.len() as u64);
        assert_eq!(fault.load(Ordering::Acquire), 0);
        for v in data {
            assert_eq!(queue.pop(), Some([v, 0.]));
        }
    }

    #[test]
    fn writer_failure_uses_saved_duration_and_never_submits_partial_audio() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let mut session = finalized_session(&store, 3);
        session.writer.take().unwrap().join().unwrap().unwrap();
        session.writer = Some(std::thread::spawn(|| {
            Err(wav_error(
                "test",
                "write",
                hound::Error::IoError(std::io::Error::other("private_path")),
            ))
        }));
        session.fault.store(3, Ordering::Release);
        let e = finish(&store, session, false, &RecordedFeedback::default()).unwrap_err();
        assert_eq!(e.category, "disk_write");
        assert!(!e.message.contains("private_path"));
        assert_eq!(store.entries(0).unwrap()[0].duration, 3.);
        assert!(store.jobs().unwrap().is_empty());
    }

    fn interrupted(store: &Store, canceled: bool) -> Journal {
        let j = Journal {
            id: id(),
            snapshot: Snapshot::capture(&Settings::default(), Preset::seed()),
            state: if canceled { "canceled" } else { "recording" }.into(),
            created: now(),
            sample_rate: 24000,
            channels: 1,
        };
        let path = store.root.join("audio").join(format!("{}.wav.part", j.id));
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 24000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for _ in 0..2400 {
            writer.write_sample(0.05f32).unwrap();
        }
        writer.finalize().unwrap();
        // Simulate samples reaching disk after the last header checkpoint.
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        for _ in 0..2400 {
            file.write_all(&0.1f32.to_le_bytes()).unwrap();
        }
        file.sync_all().unwrap();
        save_journal(store, &j).unwrap();
        j
    }
    #[derive(Default)]
    struct RecordedFeedback(std::sync::Mutex<Vec<String>>);
    impl CaptureFeedback for RecordedFeedback {
        fn changed(&self) {}
        fn event(&self, event: &str) {
            self.0.lock().unwrap().push(event.into());
        }
        fn queued(&self) {
            self.0.lock().unwrap().push("queued".into());
        }
    }
    fn finalized_session(store: &Store, seconds: u64) -> Session {
        let rate = 1000u32;
        let count = seconds * u64::from(rate);
        let j = Journal {
            id: id(),
            snapshot: Snapshot::capture(&Settings::default(), Preset::seed()),
            state: "recording".into(),
            created: now(),
            sample_rate: rate,
            channels: 1,
        };
        store.reserve(&j.id).unwrap();
        save_journal(store, &j).unwrap();
        let path = store.root.join("audio").join(format!("{}.wav.part", j.id));
        hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: rate,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap()
        .finalize()
        .unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        // Sparse, valid PCM keeps the full-hour contract cheap while retaining real file I/O.
        file.set_len(file.metadata().unwrap().len() + count * 4)
            .unwrap();
        drop(file);
        repair_wav(&path, j.channels).unwrap();
        Session {
            signal: Arc::new(AtomicBool::new(false)),
            watch: signal::Watch::new(Instant::now()),
            realtime: None,
            stream: None,
            samples: Arc::new(AtomicU64::new(count)),
            max_samples: 3600 * u64::from(rate),
            done: Arc::new(AtomicBool::new(false)),
            fault: Arc::new(AtomicU8::new(0)),
            writer: Some(std::thread::spawn(move || Ok(count))),
            journal: j,
        }
    }
    #[test]
    fn normal_stop_auto_cap_and_quit_share_durable_finalization_contract() {
        // Stop, auto-cap, and Stop-and-quit all call finish(cancel=false).
        for seconds in [1, 3600, 2] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path()).unwrap();
            let session = finalized_session(&store, seconds);
            let identifier = session.journal.id.clone();
            let feedback = RecordedFeedback::default();
            finish(&store, session, false, &feedback).unwrap();
            let entries = store.entries(0).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].duration, seconds as f64);
            let original = store.path(entries[0].audio.as_ref().unwrap()).unwrap();
            assert_eq!(
                hound::WavReader::open(original).unwrap().duration(),
                seconds as u32 * 1000
            );
            let jobs = store.jobs().unwrap();
            assert_eq!(jobs.len(), 1);
            assert_eq!(jobs[0].entry_id, identifier);
            assert_eq!(jobs[0].status, "queued");
            assert!(jobs[0].eligible);
            assert!(!journal_path(&store, &identifier).exists());
            assert_eq!(*feedback.0.lock().unwrap(), ["stopped", "queued"]);
        }
    }
    /// A read-only original makes the post-rename durability flush fail on Windows and on
    /// Unix (EACCES). Root ignores file modes, so the Unix run is skipped there.
    #[test]
    fn genuine_flush_failure_preserves_audio_and_journal_without_admission() {
        #[cfg(unix)]
        // SAFETY: geteuid has no preconditions and cannot fail.
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("skipped: file modes do not restrict root");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let session = finalized_session(&store, 1);
        let identifier = session.journal.id.clone();
        let part = store
            .root
            .join("audio")
            .join(format!("{identifier}.wav.part"));
        let original_permissions = part.metadata().unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        std::fs::set_permissions(&part, permissions).unwrap();
        assert!(finish(&store, session, false, &RecordedFeedback::default()).is_err());
        let original = store.root.join("audio").join(format!("{identifier}.wav"));
        let preserved = if original.exists() { original } else { part };
        assert!(preserved.metadata().unwrap().len() > 4000);
        assert!(journal_path(&store, &identifier).exists());
        assert!(store.entries(0).unwrap().is_empty());
        assert!(store.jobs().unwrap().is_empty());
        std::fs::set_permissions(preserved, original_permissions).unwrap();
    }
    #[test]
    fn microphone_permission_denial_is_actionable_before_any_stream_opens() {
        let unexpected = || panic!("must not request an already decided permission");
        assert!(access_decision(MicrophoneAccess::Granted, unexpected).is_ok());
        let denied = access_decision(MicrophoneAccess::Denied, unexpected).unwrap_err();
        assert_eq!(denied.category, "permission");
        assert!(denied.message.contains("Privacy & Security > Microphone"));
        let mut requested = false;
        let undetermined =
            access_decision(MicrophoneAccess::Undetermined, || requested = true).unwrap_err();
        assert!(requested);
        assert_eq!(undetermined.category, "permission");
        assert!(undetermined.message.contains("start recording again"));
        #[cfg(not(target_os = "macos"))]
        assert!(ensure_microphone_access().is_ok());
    }
    #[test]
    fn malformed_capture_journal_does_not_block_other_recovery_or_fresh_work() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let invalid = interrupted(&store, false);
        let good = interrupted(&store, false);
        let original = store
            .root
            .join("audio")
            .join(format!("{}.wav.part", invalid.id));
        let bytes = std::fs::read(&original).unwrap();
        std::fs::write(journal_path(&store, &invalid.id), b"{partial").unwrap();
        recover(&store).unwrap();
        assert!(store.entry(&good.id).is_ok());
        assert!(store.entry(&invalid.id).is_err());
        assert_eq!(std::fs::read(original).unwrap(), bytes);
        assert!(!store.recovery_warnings().is_empty());
        let session = finalized_session(&store, 1);
        finish(&store, session, false, &RecordedFeedback::default()).unwrap();
        assert_eq!(store.entries(0).unwrap().len(), 2);
    }
    #[test]
    fn interrupted_cancellation_journal_update_never_resurrects_recording() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let j = interrupted(&store, false);
        let path = journal_path(&store, &j.id);
        std::fs::write(path.with_extension("journal.new"), b"{partial cancellation").unwrap();
        recover(&store).unwrap();
        assert!(store.entries(0).unwrap().is_empty());
        assert!(store.jobs().unwrap().is_empty());
        assert!(!store.recovery_warnings().is_empty());
        assert!(store
            .root
            .join("audio")
            .join(format!("{}.wav.part", j.id))
            .exists());
        recover(&store).unwrap();
        assert!(store.entries(0).unwrap().is_empty());
    }
    #[test]
    fn repairs_checkpointed_original_and_never_submits_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let j = interrupted(&store, false);
        recover(&store).unwrap();
        let e = store.entry(&j.id).unwrap();
        assert!((e.duration - 0.2).abs() < 0.0001);
        assert!(e.audio.is_some());
        assert!(store.jobs().unwrap().is_empty());
    }
    #[test]
    fn cancellation_marker_prevents_resurrection() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let j = interrupted(&store, true);
        recover(&store).unwrap();
        assert!(store.entries(0).unwrap().is_empty());
        assert!(!store
            .root
            .join("audio")
            .join(format!("{}.wav.part", j.id))
            .exists());
    }
}
