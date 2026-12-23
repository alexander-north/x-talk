//! Explicitly enabled, isolated debug acceptance backend. Never compiled into release builds.
use crate::{
    credentials::CredentialStore,
    domain::*,
    media::{AudioInfo, MediaProcessor, PreparedAudio},
    providers::{TranscriptionProvider, TransformationProvider},
};
use async_trait::async_trait;
use std::path::Path;
pub fn enabled() -> bool {
    std::env::var("XTALK_TEST_PROVIDERS").as_deref() == Ok("1")
        && std::env::var_os("XTALK_TEST_DATA_DIR").is_some()
}
/// A dedicated acceptance run uses the real capture clock and writer, but
/// substitutes silence followed by a tone and rejects only the final auto-copy.
pub fn feedback_fixture() -> bool {
    enabled() && std::env::var("XTALK_TEST_FEEDBACK").as_deref() == Ok("1")
}

pub fn feedback_frame(frame: u64, rate: u32) -> [f32; 2] {
    let sample = if frame < 7 * u64::from(rate) {
        0.
    } else {
        (frame as f32 * 440. * std::f32::consts::TAU / rate as f32).sin() * 0.1
    };
    [sample; 2]
}

pub struct TestProviders;
#[async_trait]
impl crate::meetings::providers::MeetingProvider for TestProviders {
    fn check_key(&self, _: &str) -> Result<()> {
        Ok(())
    }
    async fn upload(&self, _: &Path) -> Result<String> {
        Ok("https://fixture.invalid/audio".into())
    }
    async fn submit(&self, _: &str) -> Result<String> {
        Ok("fixture-meeting".into())
    }
    async fn poll(&self, _: &str) -> Result<crate::meetings::providers::Poll> {
        let raw = serde_json::json!({"speech_model_used":"acceptance-fixture","utterances":[
            {"speaker":"A","start":0,"end":1000,"text":"Let's send the updated proposal tomorrow.","words":[]},
            {"speaker":"B","start":1000,"end":2000,"text":"Agreed. I will send it.","words":[]}
        ]});
        Ok(crate::meetings::providers::Poll::Complete(
            crate::meetings::providers::normalize(&raw)?,
        ))
    }
    async fn brief(
        &self,
        meeting: &crate::meetings::domain::Meeting,
    ) -> Result<crate::meetings::providers::GeneratedBrief> {
        use crate::meetings::domain::*;
        Ok(crate::meetings::providers::GeneratedBrief {
            model: Some("fixture-brief".into()),
            content: BriefContent {
                summary_segment_ids: meeting
                    .transcript
                    .as_ref()
                    .map(|t| t.turns.iter().take(2).map(|t| t.id.clone()).collect())
                    .unwrap_or_default(),
                title: "Updated proposal and next steps".into(),
                summary: "The speakers agreed to send an updated proposal tomorrow.".into(),
                topics: vec![Evidence {
                    text: "Updated proposal".into(),
                    segment_ids: vec!["seg_1".into()],
                }],
                decisions: vec![Evidence {
                    text: "Send the updated proposal.".into(),
                    segment_ids: vec!["seg_1".into(), "seg_2".into()],
                }],
                actions: vec![ActionItem {
                    text: "Send the proposal".into(),
                    segment_ids: vec!["seg_2".into()],
                    owner: Some("Speaker B".into()),
                    due: Some("tomorrow".into()),
                }],
                open_questions: vec![],
                suggested_follow_ups: vec!["Who should receive the proposal?".into()],
            },
        })
    }
}
#[async_trait]
impl crate::realtime::StreamingProvider for TestProviders {
    async fn stream(
        &self,
        _: u32,
        _: Transcription,
        mut audio: tokio::sync::mpsc::Receiver<Vec<i16>>,
        preview: crate::realtime::Preview,
    ) -> Result<String> {
        let mut heard = false;
        while audio.recv().await.is_some() {
            if !heard {
                heard = true;
                preview(crate::realtime::LivePreview {
                    text: "Acceptance live preview.".into(),
                    status: "streaming".into(),
                    error: None,
                });
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        Ok("Acceptance final real-time transcript.".into())
    }
}
#[async_trait]
impl MediaProcessor for TestProviders {
    async fn probe(&self, path: &Path) -> Result<AudioInfo> {
        let wav = hound::WavReader::open(path).map_err(|_| AppError::input("Invalid test WAV."))?;
        let duration = wav.duration() as f64 / wav.spec().sample_rate as f64;
        if duration <= 0. {
            return Err(AppError::input("Test recording has no samples."));
        }
        Ok(AudioInfo {
            duration,
            bytes: path.metadata()?.len(),
        })
    }
    async fn prepare(&self, path: &Path, _: &Path, _: &Snapshot) -> Result<PreparedAudio> {
        // Real device and writer, with deterministic processing even on a silent microphone.
        let info = self.probe(path).await?;
        Ok(PreparedAudio {
            path: path.into(),
            bytes: info.bytes,
            mime: "audio/wav",
        })
    }
}
#[async_trait]
impl TranscriptionProvider for TestProviders {
    async fn transcribe(
        &self,
        _: &PreparedAudio,
        job: &Job,
        _: &(dyn Fn(String) -> Result<()> + Send + Sync),
    ) -> Result<String> {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        // Lets the native suite exercise recovery from a failed provider request.
        if job.snapshot.transcription.prompt == "acceptance failure" {
            return Err(AppError::new(
                "transcribing",
                "provider",
                "Acceptance provider failure.",
            ));
        }
        Ok("Acceptance raw transcript.".into())
    }
}
#[async_trait]
impl TransformationProvider for TestProviders {
    async fn transform(&self, _: &str, _: &Preset) -> Result<String> {
        // Leave an observable transcription-only stage for native card-arrival regression tests.
        tokio::time::sleep(std::time::Duration::from_millis(2400)).await;
        Ok("Acceptance transformed output.".into())
    }
}
fn disabled_keys() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static KEYS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    KEYS.get_or_init(Default::default)
}
impl CredentialStore for TestProviders {
    fn get(&self, provider: &str) -> Result<String> {
        if disabled_keys().lock().unwrap().contains(provider) {
            return Err(AppError::input("No test key configured."));
        }
        Ok("acceptance-placeholder".into())
    }
    fn set(&self, provider: &str, _: &str) -> Result<()> {
        disabled_keys().lock().unwrap().remove(provider);
        Ok(())
    }
    fn delete(&self, provider: &str) -> Result<()> {
        disabled_keys().lock().unwrap().insert(provider.into());
        Ok(())
    }
}
