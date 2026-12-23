use serde::{Deserialize, Serialize};
use uuid::Uuid;
/// A preview is valid only for the same library, limit and set of unprotected assets.
#[derive(Serialize)]
pub struct RetentionPreview {
    pub recordings: usize,
    pub files: usize,
    pub protected: usize,
    pub token: String,
}

impl RetentionPreview {
    pub fn new(
        library: &str,
        limit: Option<u32>,
        assets: &mut [(String, usize)],
        protected: usize,
    ) -> Result<Self> {
        use sha2::{Digest, Sha256};
        if limit.is_some_and(|n| !(1..=100_000).contains(&n)) {
            return Err(AppError::input("Choose a limit from 1 to 100000."));
        }
        assets.sort_unstable();
        let token = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(library, limit, &assets, protected))?)
        );
        Ok(Self {
            recordings: assets.len(),
            files: assets.iter().map(|(_, n)| n).sum(),
            protected,
            token,
        })
    }
    pub fn verify(&self, token: &str) -> Result<()> {
        if self.token != token {
            return Err(AppError::input(
                "The audio library changed. Preview the new limit again.",
            ));
        }
        Ok(())
    }
}

pub const CAPACITY: usize = 20;
pub const MAX_SECONDS: f64 = 3600.0;
pub type Result<T> = std::result::Result<T, AppError>;
#[derive(Debug, Clone, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct AppError {
    pub stage: String,
    pub category: String,
    pub message: String,
    pub recovery: String,
}
impl AppError {
    pub fn new(stage: &str, category: &str, message: impl Into<String>) -> Self {
        Self {
            stage: stage.into(),
            category: category.into(),
            message: message.into(),
            recovery: "Review settings and retry the affected stage.".into(),
        }
    }
    pub fn input(message: impl Into<String>) -> Self {
        Self::new("validation", "invalid_input", message)
    }
}
impl From<rusqlite::Error> for AppError {
    fn from(error: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(code, _) = &error {
            tracing::error!(kind = ?code.code, sqlite_code = code.extended_code, "database_operation_failed");
        } else {
            tracing::error!("database_operation_failed");
        }
        Self::new(
            "storage",
            "database",
            "Local database operation failed. Check available disk space.",
        )
    }
}
impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        tracing::error!(kind = ?error.kind(), os_error = error.raw_os_error(), "file_operation_failed");
        Self::new(
            "storage",
            "io",
            "File operation failed. Check disk space and file access.",
        )
    }
}
impl From<serde_json::Error> for AppError {
    fn from(error: serde_json::Error) -> Self {
        tracing::warn!(line = error.line(), column = error.column(), "invalid_json");
        Self::new(
            "storage",
            "format",
            "Stored data or provider response has an invalid format.",
        )
    }
}
pub fn id() -> String {
    Uuid::new_v4().to_string()
}
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
pub fn valid_id(id: &str) -> Result<()> {
    Uuid::parse_str(id)
        .map(|_| ())
        .map_err(|_| AppError::input("Invalid entry identifier."))
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transcription {
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub temperature: Option<f64>,
    /// OpenRouter's real-time model. Empty selects the provider's default.
    #[serde(default)]
    pub realtime_model: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    #[default]
    Batch,
    Realtime,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RealtimeOutcome {
    pub result: Result<String>,
    /// Time from Stop until all streamed audio has a final transcript.
    pub finalize_ms: u64,
}
/// Real-time models OpenRouter relays; the first is the default.
pub const OPENROUTER_REALTIME: [&str; 2] =
    ["elevenlabs/scribe-v2-realtime", "elevenlabs/scribe-v3-live"];
/// The model a real-time microphone recording streams to.
pub fn realtime_model(t: &Transcription) -> &str {
    match t.provider.as_str() {
        "openrouter" if t.realtime_model.is_empty() => OPENROUTER_REALTIME[0],
        "openrouter" => &t.realtime_model,
        _ => "scribe_v2_realtime",
    }
}
/// Longest microphone recording. OpenRouter ends a real-time session at 30 minutes, so stop
/// early enough for the final segment to be confirmed inside it.
pub fn recording_limit_seconds(mode: TranscriptionMode, t: &Transcription) -> u64 {
    if mode == TranscriptionMode::Realtime && t.provider == "openrouter" {
        29 * 60
    } else {
        3600
    }
}
fn validate_realtime_model(t: &Transcription) -> Result<()> {
    if t.realtime_model.is_empty()
        || (t.provider == "openrouter" && OPENROUTER_REALTIME.contains(&t.realtime_model.as_str()))
    {
        return Ok(());
    }
    Err(AppError::input("Unsupported real-time model."))
}
pub fn validate_realtime(t: &Transcription) -> Result<()> {
    validate_realtime_model(t)?;
    if t.provider == "openrouter" {
        // Vocabulary hints are not sent: the relay refuses them.
        return validate_context(t);
    }
    if t.provider != "elevenlabs" || t.model != "scribe_v2" {
        return Err(AppError::input(
            "Real-time recording requires ElevenLabs or OpenRouter.",
        ));
    }
    validate_context(t)?;
    if context_terms(t).len() > 50 {
        return Err(AppError::input(
            "Real-time transcription supports at most 50 vocabulary phrases.",
        ));
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub revision: u64,
    pub name: String,
    pub description: String,
    pub provider: String,
    pub model: String,
    pub system: String,
    pub user: String,
    pub temperature: Option<f64>,
    #[serde(default)]
    pub reasoning: Option<String>,
}
impl Preset {
    pub fn seed() -> Self {
        Self {
            id: "00000000-0000-4000-8000-000000000001".into(),
            revision: 1,
            name: "Conservative cleanup".into(),
            description:
                "Remove transcription artifacts while preserving meaning and conversational voice."
                    .into(),
            provider: "openai".into(),
            model: "gpt-6-luna".into(),
            system: include_str!("../../prompts/conservative-cleanup.system.md").into(),
            user: include_str!("../../prompts/conservative-cleanup.user.md").into(),
            temperature: None,
            reasoning: None,
        }
    }
    pub fn validate(&self) -> Result<()> {
        valid_id(&self.id)?;
        if self.name.trim().is_empty()
            || self.name.len() > 100
            || self.description.len() > 4000
            || self.system.len() > 100_000
            || self.user.len() > 100_000
        {
            return Err(AppError::input("Preset name or prompt length is invalid."));
        }
        if self.user.matches("{{input}}").count() != 1 {
            return Err(AppError::input(
                "The user prompt must contain exactly one {{input}} placeholder.",
            ));
        }
        let m = model(&self.provider, &self.model, "transformation")?;
        let effort = self.reasoning.as_deref().unwrap_or(m.default_reasoning);
        if !m.reasoning.contains(&effort) {
            return Err(AppError::input(
                "Select a supported thinking level for this model.",
            ));
        }
        validate_temperature(
            self.temperature,
            if matches!(effort, "none" | "off") {
                m.temperature
            } else {
                None
            },
        )?;
        Ok(())
    }
    pub fn render(&self, input: &str) -> Result<String> {
        self.validate()?;
        Ok(self.user.replacen("{{input}}", input, 1))
    }
}
/// One editable transformation. Legacy preset identity/metadata stay internal for compatibility.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transformation {
    pub revision: u64,
    pub provider: String,
    pub model: String,
    pub system: String,
    pub user: String,
    pub temperature: Option<f64>,
    #[serde(default)]
    pub reasoning: Option<String>,
}
impl From<Preset> for Transformation {
    fn from(p: Preset) -> Self {
        Self {
            revision: p.revision,
            provider: p.provider,
            model: p.model,
            system: p.system,
            user: p.user,
            temperature: p.temperature,
            reasoning: p.reasoning,
        }
    }
}
impl Transformation {
    pub fn with_metadata(self, mut legacy: Preset) -> Result<Preset> {
        legacy.provider = self.provider;
        legacy.model = self.model;
        legacy.system = self.system;
        legacy.user = self.user;
        legacy.temperature = self.temperature;
        legacy.reasoning = self.reasoning;
        legacy.validate()?;
        Ok(legacy)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sounds {
    pub started: bool,
    pub stopped: bool,
    pub canceled: bool,
    pub transcribed: bool,
    pub transformed: bool,
    /// Added after the original five cues; older saved settings enable it.
    #[serde(default = "failed_sound_default")]
    pub failed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shortcuts {
    pub toggle: String,
    pub cancel: String,
}
/// Sources the meeting recorder starts with, kept between recordings and restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingSources {
    pub microphone: bool,
    pub system: bool,
    /// `None` follows the dictation microphone; an empty string is the system default.
    pub microphone_device: Option<String>,
    /// `None` is the system default output.
    pub output_device: Option<String>,
}
impl Default for MeetingSources {
    fn default() -> Self {
        Self {
            microphone: true,
            system: true,
            microphone_device: None,
            output_device: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub transcription_mode: TranscriptionMode,
    pub revision: u64,
    pub schema: u32,
    pub microphone: Option<String>,
    pub transcription: Transcription,
    pub transform: bool,
    pub preset_id: String,
    pub compression: bool,
    pub silence_removal: bool,
    pub copy_raw: bool,
    pub copy_transformed: bool,
    /// Also paste the automatically copied result where the user was typing.
    #[serde(default)]
    pub paste_at_cursor: bool,
    #[serde(default)]
    pub meeting_sources: MeetingSources,
    pub sounds: Sounds,
    pub keep_audio: Option<u32>,
    pub theme: String,
    pub topmost: bool,
    pub autostart: bool,
    pub close_to_tray: bool,
    /// Play animations even when the system asks for reduced motion.
    #[serde(default)]
    pub always_show_effects: bool,
    #[serde(default = "diagnostic_logging_default")]
    pub diagnostic_logging: bool,
    #[serde(default = "diagnostic_logging_default")]
    pub check_updates: bool,
    pub shortcuts: Shortcuts,
}
fn diagnostic_logging_default() -> bool {
    true
}
fn failed_sound_default() -> bool {
    true
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            transcription_mode: TranscriptionMode::Batch,
            revision: 1,
            schema: 1,
            microphone: None,
            transcription: Transcription {
                provider: "openai".into(),
                model: "gpt-transcribe".into(),
                prompt: String::new(),
                temperature: None,
                realtime_model: String::new(),
            },
            transform: false,
            preset_id: Preset::seed().id,
            compression: true,
            silence_removal: false,
            copy_raw: true,
            copy_transformed: true,
            paste_at_cursor: false,
            meeting_sources: MeetingSources::default(),
            sounds: Sounds {
                started: true,
                stopped: true,
                canceled: true,
                transcribed: true,
                transformed: true,
                failed: true,
            },
            keep_audio: Some(100),
            theme: "system".into(),
            topmost: false,
            autostart: false,
            close_to_tray: true,
            always_show_effects: false,
            diagnostic_logging: true,
            check_updates: true,
            shortcuts: Shortcuts {
                toggle: "Ctrl+Alt+Space".into(),
                cancel: "Ctrl+Alt+Escape".into(),
            },
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        if self.transcription_mode == TranscriptionMode::Realtime {
            validate_realtime(&self.transcription)?;
        }
        let m = model(
            &self.transcription.provider,
            &self.transcription.model,
            "transcription",
        )?;
        validate_temperature(self.transcription.temperature, m.temperature)?;
        validate_realtime_model(&self.transcription)?;
        if !m.prompt && !self.transcription.prompt.is_empty() {
            return Err(AppError::input(
                "This model does not support a context prompt.",
            ));
        }
        validate_context(&self.transcription)?;
        if self.transcription.prompt.len() > 4000 {
            return Err(AppError::input(
                "Context prompt is too long (maximum 4000 bytes).",
            ));
        }
        if self.keep_audio == Some(0) || self.keep_audio.is_some_and(|n| n > 100_000) {
            return Err(AppError::input(
                "Audio retention must be between 1 and 100000, or keep everything.",
            ));
        }
        if !["system", "day", "night"].contains(&self.theme.as_str()) {
            return Err(AppError::input("Invalid theme."));
        }
        if !self.shortcuts.toggle.trim().is_empty()
            && self
                .shortcuts
                .toggle
                .trim()
                .eq_ignore_ascii_case(self.shortcuts.cancel.trim())
        {
            return Err(AppError::input("Shortcuts must be distinct."));
        }
        Ok(())
    }
}
pub fn context_terms(t: &Transcription) -> Vec<&str> {
    t.prompt
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}
pub fn validate_context(t: &Transcription) -> Result<()> {
    let keyterms = catalog().iter().any(|m| {
        m.provider == t.provider && m.id == t.model && m.context_field == Some("keyterms")
    });
    if keyterms {
        let terms = context_terms(t);
        if terms.len() > 100
            || terms.iter().any(|s| {
                s.chars().count() >= 50
                    || s.split_whitespace().count() > 5
                    || s.contains(['<', '>', '{', '}', '[', ']', '\\'])
            })
        {
            return Err(AppError::input("Use at most 100 vocabulary phrases, fewer than 50 characters and at most five words each. Angle brackets, braces, brackets and backslashes are unsupported."));
        }
    }
    if t.provider == "deepgram" && t.prompt.len() > 500 {
        return Err(AppError::input(
            "Vocabulary hints exceed the conservative 500-byte token budget.",
        ));
    }
    Ok(())
}
fn validate_temperature(value: Option<f64>, range: Option<[f64; 2]>) -> Result<()> {
    if let Some(v) = value {
        if range.is_none_or(|r| !v.is_finite() || v < r[0] || v > r[1]) {
            return Err(AppError::input(
                "Temperature is unsupported or outside the model's range.",
            ));
        }
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub transcription_mode: TranscriptionMode,
    pub schema: u32,
    pub transcription: Transcription,
    pub preset: Option<Preset>,
    pub compression: bool,
    pub silence_removal: bool,
    pub copy_raw: bool,
    pub copy_transformed: bool,
    #[serde(default)]
    pub paste_at_cursor: bool,
}
impl Snapshot {
    pub fn capture(s: &Settings, p: Preset) -> Self {
        Self {
            transcription_mode: s.transcription_mode,
            schema: 1,
            transcription: s.transcription.clone(),
            preset: s.transform.then_some(p),
            compression: s.compression,
            silence_removal: s.silence_removal,
            copy_raw: s.copy_raw,
            copy_transformed: s.copy_transformed,
            paste_at_cursor: s.paste_at_cursor,
        }
    }
}
fn recording_page_size() -> u32 {
    50
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordingQuery {
    pub search: String,
    pub sort: String,
    pub descending: bool,
    pub offset: u32,
    #[serde(default = "recording_page_size")]
    pub page_size: u32,
}
#[derive(Serialize)]
pub struct RecordingPage {
    pub entries: Vec<Entry>,
    pub total: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub created: String,
    pub source: String,
    pub title: String,
    pub subtitle: String,
    pub subtitle_manual: bool,
    pub revision: u64,
    pub audio: Option<String>,
    pub duration: f64,
    pub bytes: u64,
    pub transcript: Option<String>,
    pub transcript_revision: u64,
    /// The first successful transcription, kept through edits and retries.
    #[serde(default)]
    pub original_transcript: Option<String>,
    /// Somebody deleted the original, so a later retry must not store another one.
    #[serde(default)]
    pub original_removed: bool,
    pub transformed: Option<String>,
    pub transformed_revision: Option<u64>,
    #[serde(default)]
    pub transcription_ms: Option<u64>,
    #[serde(default)]
    pub transformation_ms: Option<u64>,
    pub transcript_model: Option<String>,
    pub transform_model: Option<String>,
}
impl Entry {
    pub fn new(
        id: String,
        source: &str,
        title: String,
        audio: Option<String>,
        duration: f64,
        bytes: u64,
    ) -> Self {
        Self {
            id,
            created: now(),
            source: source.into(),
            title,
            subtitle: String::new(),
            subtitle_manual: false,
            revision: 1,
            audio,
            duration,
            bytes,
            transcript: None,
            transcript_revision: 0,
            original_transcript: None,
            original_removed: false,
            transformed: None,
            transformed_revision: None,
            transcription_ms: None,
            transformation_ms: None,
            transcript_model: None,
            transform_model: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    #[serde(default)]
    pub realtime: Option<RealtimeOutcome>,
    pub id: String,
    pub entry_id: String,
    pub seq: i64,
    pub kind: String,
    pub stage: String,
    pub status: String,
    pub snapshot: Snapshot,
    pub input: Option<String>,
    pub input_revision: u64,
    pub remote_id: Option<String>,
    pub error: Option<AppError>,
    pub delivery: String,
    #[serde(default)]
    pub delivery_kind: Option<String>,
    pub eligible: bool,
}
/// Lightweight job status for frequent UI refreshes. Deserializing it directly from a stored job
/// document skips the snapshot, transcript input and real-time result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobView {
    pub id: String,
    pub entry_id: String,
    pub seq: i64,
    pub kind: String,
    pub stage: String,
    pub status: String,
    pub remote_id: Option<String>,
    pub error: Option<AppError>,
    pub delivery: String,
    #[serde(default)]
    pub delivery_kind: Option<String>,
    pub eligible: bool,
}
impl From<Job> for JobView {
    fn from(j: Job) -> Self {
        Self {
            id: j.id,
            entry_id: j.entry_id,
            seq: j.seq,
            kind: j.kind,
            stage: j.stage,
            status: j.status,
            remote_id: j.remote_id,
            error: j.error,
            delivery: j.delivery,
            delivery_kind: j.delivery_kind,
            eligible: j.eligible,
        }
    }
}
impl Job {
    pub fn can_poll_transcription(&self) -> bool {
        self.stage == "transcribing"
            && self.snapshot.transcription.provider == "assemblyai"
            && self.remote_id.as_ref().is_some_and(|id| !id.is_empty())
    }
    pub fn requires_explicit_retry(&self) -> bool {
        self.stage == "transforming"
            || (self.stage == "transcribing"
                && !self.can_poll_transcription()
                && !(self.snapshot.transcription_mode == TranscriptionMode::Realtime
                    && self.realtime.as_ref().is_some_and(|r| r.result.is_ok())))
    }
    pub fn new(entry_id: String, kind: &str, mut snapshot: Snapshot, eligible: bool) -> Self {
        if kind != "initial" {
            snapshot.transcription_mode = TranscriptionMode::Batch;
        }
        Self {
            realtime: None,
            id: id(),
            entry_id,
            seq: 0,
            kind: kind.into(),
            stage: "queued".into(),
            status: "queued".into(),
            snapshot,
            input: None,
            input_revision: 0,
            remote_id: None,
            error: None,
            delivery: "pending".into(),
            delivery_kind: None,
            eligible,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Model {
    pub provider: &'static str,
    pub id: &'static str,
    pub stage: &'static str,
    pub prompt: bool,
    pub context_field: Option<&'static str>,
    pub temperature: Option<[f64; 2]>,
    pub max_bytes: u64,
    pub context: u32,
    pub output: u32,
    pub label: &'static str,
    pub description: &'static str,
    pub reasoning: Vec<&'static str>,
    pub default_reasoning: &'static str,
}
/// OpenRouter caps transcription uploads at 25 MB whichever provider serves the model.
const OPENROUTER_MAX_UPLOAD: u64 = 25_000_000;
pub fn catalog() -> Vec<Model> {
    vec![
        Model {
            provider: "openai",
            id: "gpt-transcribe",
            stage: "transcription",
            prompt: true,
            context_field: Some("prompt"),
            temperature: None,
            max_bytes: 25_000_000,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "openai",
            id: "whisper-1",
            stage: "transcription",
            prompt: true,
            context_field: Some("prompt"),
            temperature: Some([0., 1.]),
            max_bytes: 25_000_000,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "assemblyai",
            id: "universal-3-5-pro",
            stage: "transcription",
            prompt: true,
            context_field: Some("prompt"),
            temperature: None,
            max_bytes: 2_200_000_000,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "elevenlabs",
            id: "scribe_v2",
            stage: "transcription",
            prompt: true,
            context_field: Some("keyterms"),
            temperature: Some([0., 2.]),
            max_bytes: 5_000_000_000,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "deepgram",
            id: "nova-3",
            stage: "transcription",
            prompt: true,
            context_field: Some("keyterm"),
            temperature: None,
            max_bytes: 2_000_000_000,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "openrouter",
            id: "openai/gpt-transcribe",
            stage: "transcription",
            prompt: true,
            context_field: Some("prompt"),
            temperature: None,
            max_bytes: OPENROUTER_MAX_UPLOAD,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "openrouter",
            id: "openai/whisper-large-v3",
            stage: "transcription",
            prompt: true,
            context_field: Some("prompt"),
            temperature: Some([0., 1.]),
            max_bytes: OPENROUTER_MAX_UPLOAD,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "openrouter",
            id: "openai/whisper-1",
            stage: "transcription",
            prompt: true,
            context_field: Some("prompt"),
            temperature: Some([0., 1.]),
            max_bytes: OPENROUTER_MAX_UPLOAD,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        Model {
            provider: "openrouter",
            id: "elevenlabs/scribe-v2",
            stage: "transcription",
            prompt: true,
            context_field: Some("keyterms"),
            temperature: Some([0., 1.]),
            max_bytes: OPENROUTER_MAX_UPLOAD,
            context: 0,
            output: 0,
            label: "",
            description: "",
            reasoning: vec![],
            default_reasoning: "none",
        },
        text_model(
            "openai",
            "gpt-6-luna",
            "GPT-6 Luna · fast / recommended",
            "Efficient everyday transcript cleanup.",
            &["none", "low", "medium", "high", "xhigh", "max"],
            "none",
        ),
        text_model(
            "openai",
            "gpt-5-nano",
            "GPT-5 nano · legacy / economical",
            "Small legacy option for straightforward cleanup; compare accuracy on your speech.",
            &["minimal", "low", "medium", "high"],
            "minimal",
        ),
        text_model(
            "openai",
            "gpt-5-mini",
            "GPT-5 mini · legacy / balanced",
            "A legacy choice for well-defined editing tasks.",
            &["minimal", "low", "medium", "high"],
            "minimal",
        ),
        text_model(
            "openai",
            "gpt-5.4-mini",
            "GPT-5.4 mini · fast / capable",
            "A compact model with optional thinking.",
            &["none", "low", "medium", "high", "xhigh"],
            "none",
        ),
        text_model(
            "openai",
            "gpt-6.1-sol",
            "GPT-6.1 Sol · more capable",
            "For more demanding edits; reasoning increases time and cost.",
            &["low", "medium", "high", "xhigh", "max"],
            "low",
        ),
        text_model(
            "openai",
            "gpt-6-astra",
            "GPT-6 Astra · highest capability",
            "For difficult, quality-first work; start with low thinking effort.",
            &["low", "medium", "high", "xhigh", "max"],
            "low",
        ),
        text_model(
            "openrouter",
            "openai/gpt-6-luna",
            "GPT-6 Luna · fast / recommended",
            "Efficient everyday transcript cleanup, billed through OpenRouter.",
            &["none", "low", "medium", "high", "xhigh", "max"],
            "none",
        ),
        text_model(
            "openrouter",
            "openai/gpt-6.2-sol",
            "GPT-6.2 Sol · more capable",
            "For more demanding edits; reasoning increases time and cost.",
            &["low", "medium", "high", "xhigh", "max"],
            "low",
        ),
        text_model(
            "anthropic",
            "claude-haiku-5-5",
            "Claude Haiku 5.5 · fastest Claude",
            "A compact Claude option for routine cleanup.",
            &["off", "low", "medium", "high"],
            "off",
        ),
        text_model(
            "anthropic",
            "claude-sonnet-5-5",
            "Claude Sonnet 5.5 · balanced",
            "Balances response speed and intelligence.",
            &["off", "low", "medium", "high"],
            "off",
        ),
        text_model(
            "anthropic",
            "claude-opus-5-5",
            "Claude Opus 5.5 · more capable",
            "A more capable Claude option; thinking is always enabled.",
            &["low", "medium", "high"],
            "low",
        ),
    ]
}
fn text_model(
    provider: &'static str,
    id: &'static str,
    label: &'static str,
    description: &'static str,
    reasoning: &[&'static str],
    default_reasoning: &'static str,
) -> Model {
    // OpenRouter prefixes each model id with its vendor.
    let family = id.strip_prefix("openai/").unwrap_or(id);
    Model {
        provider,
        id,
        label,
        description,
        stage: "transformation",
        prompt: true,
        context_field: None,
        temperature: if family == "gpt-6-luna" {
            Some([0., 2.])
        } else {
            None
        },
        max_bytes: 0,
        context: if provider == "anthropic" {
            1_000_000
        } else if family.starts_with("gpt-5") {
            400_000
        } else {
            1_050_000
        },
        output: 128_000,
        reasoning: reasoning.to_vec(),
        default_reasoning,
    }
}
pub fn model(provider: &str, id: &str, stage: &str) -> Result<Model> {
    catalog()
        .into_iter()
        .find(|m| m.provider == provider && m.id == id && m.stage == stage)
        .ok_or_else(|| AppError::input("Select a supported provider and model."))
}
pub fn auto_copy(j: &Job) -> bool {
    j.eligible
        && j.kind == "initial"
        && if j.snapshot.preset.is_some() {
            j.snapshot.copy_transformed
        } else {
            j.snapshot.copy_raw
        }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_saved_before_always_show_effects_load_with_it_off() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        value.as_object_mut().unwrap().remove("always_show_effects");
        let settings: Settings = serde_json::from_value(value).unwrap();
        assert!(!settings.always_show_effects);
    }
    #[test]
    fn shortcuts_allow_removal_and_ignore_legacy_stop() {
        let mut json = serde_json::to_value(Settings::default()).unwrap();
        json["shortcuts"]["stop"] = serde_json::json!("Ctrl+Alt+Enter");
        let mut settings: Settings = serde_json::from_value(json).unwrap();
        assert!(serde_json::to_value(&settings).unwrap()["shortcuts"]
            .get("stop")
            .is_none());
        settings.shortcuts.toggle.clear();
        settings.shortcuts.cancel.clear();
        assert!(settings.validate().is_ok());
        settings.shortcuts.toggle = "Ctrl+Alt+Space".into();
        assert!(settings.validate().is_ok());
        settings.shortcuts.cancel = " ctrl+alt+space ".into();
        assert!(settings.validate().is_err());
    }

    #[test]
    fn legacy_settings_without_failure_sound_enable_it_and_new_installs_skip_autostart() {
        let mut json = serde_json::to_value(Settings::default()).unwrap();
        json["sounds"].as_object_mut().unwrap().remove("failed");
        json["sounds"]["transcribed"] = serde_json::json!(false);
        json["autostart"] = serde_json::json!(true);
        let legacy: Settings = serde_json::from_value(json).unwrap();
        assert!(legacy.sounds.failed);
        assert!(!legacy.sounds.transcribed);
        assert!(
            legacy.autostart,
            "saved settings keep their autostart choice"
        );
        assert!(!Settings::default().autostart);
        assert!(Settings::default().sounds.failed);
    }
    #[test]
    fn job_view_reads_stored_job_documents() {
        let mut job = Job::new(
            id(),
            "initial",
            Snapshot::capture(&Settings::default(), Preset::seed()),
            true,
        );
        job.seq = 7;
        job.input = Some("private transcript".into());
        let view: JobView = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(view.id, job.id);
        assert_eq!(view.seq, 7);
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::to_value(JobView::from(job)).unwrap()
        );
    }
    #[test]
    fn template_is_literal() {
        let p = Preset::seed();
        assert_eq!(
            p.render("{{input}} <script>").unwrap(),
            "<transcript>\n{{input}} <script>\n</transcript>\n"
        );
        let mut bad = p;
        bad.user = "{{input}}{{input}}".into();
        assert!(bad.validate().is_err());
    }
    #[test]
    fn copy_matrix() {
        for transform in [false, true] {
            for raw in [false, true] {
                for cleaned in [false, true] {
                    let s = Settings {
                        transform,
                        copy_raw: raw,
                        copy_transformed: cleaned,
                        ..Settings::default()
                    };
                    let snap = Snapshot::capture(&s, Preset::seed());
                    let mut j = Job::new(id(), "initial", snap, true);
                    assert_eq!(auto_copy(&j), if transform { cleaned } else { raw });
                    for kind in ["import", "transcribe", "transform"] {
                        j.kind = kind.into();
                        assert!(!auto_copy(&j));
                    }
                    j.kind = "initial".into();
                    j.eligible = false;
                    assert!(!auto_copy(&j));
                }
            }
        }
    }
}
