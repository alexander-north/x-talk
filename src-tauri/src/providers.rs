use crate::{credentials::CredentialStore, domain::*, media::PreparedAudio};
use async_trait::async_trait;
use reqwest::{
    multipart::{Form, Part},
    Body, Client, RequestBuilder,
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
fn provider_name(host: &str) -> &str {
    match host {
        "api.elevenlabs.io" => "ElevenLabs",
        "api.openai.com" => "OpenAI",
        "openrouter.ai" => "OpenRouter",
        "api.anthropic.com" => "Anthropic",
        "api.deepgram.com" => "Deepgram",
        "api.assemblyai.com" => "AssemblyAI",
        _ => "Provider",
    }
}
fn operation(stage: &str) -> &str {
    match stage {
        "transcribing" => "Transcription",
        "transforming" => "Transformation",
        "meeting_upload" => "Meeting audio upload",
        "meeting_transcription" | "meeting_poll" => "Meeting transcription",
        "meeting_brief" => "Meeting brief transformation",
        _ => stage,
    }
}
// Only structured error fields reach the UI; never dump response bodies or log them.
pub(crate) fn http_failure(
    provider: &str,
    stage: &str,
    status: reqwest::StatusCode,
    body: &[u8],
    secrets: &[String],
) -> AppError {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let detail = value
        .get("detail")
        .or_else(|| value.get("error"))
        .unwrap_or(&value);
    let code = detail
        .get("code")
        .or_else(|| detail.get("status"))
        .or_else(|| detail.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let message = detail
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| detail.as_str())
        .or_else(|| value.get("err_msg").and_then(Value::as_str))
        .unwrap_or("");
    let quota = matches!(
        code,
        "quota_exceeded" | "insufficient_quota" | "insufficient_credits" | "credit_balance_too_low"
    );
    let (category, advice) = if quota {
        (
            "quota",
            "Check your account credits, billing and usage limits before retrying.",
        )
    } else {
        match status.as_u16() {
            401 | 403 => (
                "authentication",
                "Check the API key, account credits/billing and model access.",
            ),
            402 => (
                "quota",
                "Check your account credits and billing before retrying.",
            ),
            413 => ("size", "Enable compression and retry."),
            429 => (
                "rate_limit",
                "Check account quota and rate limits before retrying.",
            ),
            400 | 404 | 422 => ("unsupported_request", "Verify the model and parameters."),
            500..=599 => (
                "provider_unavailable",
                "The provider is temporarily unavailable; billing outcome may be unknown.",
            ),
            _ => ("provider_error", "Review settings before retrying."),
        }
    };
    let mut detail = [code, message]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(": ");
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        detail = detail.replace(secret, "[redacted]");
    }
    let detail: String = detail
        .chars()
        .filter(|c| !c.is_control())
        .take(600)
        .collect();
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(" {detail}.")
    };
    AppError::new(
        stage,
        category,
        format!(
            "{} · {provider} — HTTP {status}.{detail} {advice}",
            operation(stage)
        ),
    )
}
#[async_trait]
pub trait TranscriptionProvider: Send + Sync {
    async fn transcribe(
        &self,
        audio: &PreparedAudio,
        j: &Job,
        remote: &(dyn Fn(String) -> Result<()> + Send + Sync),
    ) -> Result<String>;
}
#[async_trait]
pub trait TransformationProvider: Send + Sync {
    async fn transform(&self, input: &str, preset: &Preset) -> Result<String>;
}
pub struct Providers {
    pub(crate) client: Client,
    pub(crate) keys: Arc<dyn CredentialStore>,
}
impl Providers {
    pub fn new(keys: Arc<dyn CredentialStore>) -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(300))
                .timeout(Duration::from_secs(900))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(format!("x-talk/{}", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|_| {
                    AppError::new("network", "client", "Could not initialize HTTPS client.")
                })?,
            keys,
        })
    }
    /// Opens connections ahead of a request, so the wait after Stop does not include the
    /// handshake. The request is free: it carries no key, text or audio, and its answer is
    /// ignored. Failure only means that the real request connects for itself.
    pub async fn connect(&self, providers: &[String]) {
        let mut origins: Vec<_> = providers.iter().filter_map(|p| origin(p)).collect();
        origins.sort_unstable();
        origins.dedup();
        futures_util::future::join_all(origins.into_iter().map(|url| self.open(url))).await;
    }
    async fn open(&self, url: &str) {
        // HEAD has no body, so the connection is reusable as soon as the headers arrive.
        let request = self.client.head(url).timeout(Duration::from_secs(10));
        let connected = request.send().await.is_ok();
        tracing::info!(connected, "provider_connection_opened");
    }
    pub(crate) async fn json(&self, req: RequestBuilder, stage: &str) -> Result<Value> {
        self.json_limit(req, stage, 8 * 1024 * 1024).await
    }
    pub(crate) async fn json_limit(
        &self,
        req: RequestBuilder,
        stage: &str,
        limit: usize,
    ) -> Result<Value> {
        tracing::info!(stage, "provider_request_started");
        let request = req
            .build()
            .map_err(|_| AppError::new(stage, "request", "Could not prepare provider request."))?;
        let provider = provider_name(request.url().host_str().unwrap_or("")).to_owned();
        let secrets: Vec<String> = ["authorization", "xi-api-key", "x-api-key"]
            .iter()
            .filter_map(|name| request.headers().get(*name).and_then(|v| v.to_str().ok()))
            .map(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("Token "))
                    .unwrap_or(v)
                    .to_owned()
            })
            .collect();
        let mut response = self.client.execute(request).await.map_err(|e| {
            tracing::warn!(stage, timeout = e.is_timeout(), "provider_transport_failed");
            AppError::new(stage, if e.is_timeout() { "timeout" } else { "transport" },
                format!("{} · {provider} — Request did not complete. Its billing outcome may be unknown; review history before retrying.", operation(stage)))
        })?;
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-request-id")
            .or_else(|| response.headers().get("request-id"))
            .and_then(|v| v.to_str().ok())
            .filter(|s| {
                s.len() < 150
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
            })
            .map(str::to_owned);
        tracing::info!(
            stage,
            status = status.as_u16(),
            request_id,
            "provider_response"
        );
        if !status.is_success() {
            let mut body = Vec::new();
            // A failed/oversized error body must not hide the HTTP status.
            while let Ok(Some(chunk)) = response.chunk().await {
                if body.len() + chunk.len() > 16 * 1024 {
                    body.clear();
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            return Err(http_failure(&provider, stage, status, &body, &secrets));
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| {
            AppError::new(
                stage,
                "transport",
                "Provider response was interrupted. The billing outcome may be unknown.",
            )
        })? {
            if data.len() + chunk.len() > limit {
                return Err(AppError::new(
                    stage,
                    "response_size",
                    "Provider response exceeded the supported size.",
                ));
            }
            data.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&data)
            .map_err(|_| AppError::new(stage, "malformed", "Provider returned malformed JSON."))
    }
    async fn body(audio: &PreparedAudio) -> Result<Body> {
        let f = tokio::fs::File::open(&audio.path).await?;
        Ok(Body::wrap_stream(tokio_util::io::ReaderStream::new(f)))
    }
    async fn part(audio: &PreparedAudio) -> Result<Part> {
        Part::stream_with_length(Self::body(audio).await?, audio.bytes)
            .file_name(if audio.mime == "audio/wav" {
                "audio.wav"
            } else {
                "audio.m4a"
            })
            .mime_str(audio.mime)
            .map_err(|_| AppError::input("Invalid audio content type."))
    }
}
#[async_trait]
impl TranscriptionProvider for Providers {
    async fn transcribe(
        &self,
        audio: &PreparedAudio,
        j: &Job,
        remote: &(dyn Fn(String) -> Result<()> + Send + Sync),
    ) -> Result<String> {
        let t = &j.snapshot.transcription;
        let m = model(&t.provider, &t.model, "transcription")?;
        if audio.bytes > m.max_bytes {
            return Err(AppError::new("transcribing","size","Upload exceeds the provider's limit. Enable compression and retry; the original is retained."));
        }
        validate_context(t)?;
        let key = self.keys.get(&t.provider)?;
        let value = match t.provider.as_str() {
            "openai" => {
                let mut form = Form::new()
                    .text("model", t.model.clone())
                    .text("response_format", "json")
                    .text(
                        if t.model == "gpt-transcribe" {
                            "languages[]"
                        } else {
                            "language"
                        },
                        "en",
                    )
                    .part("file", Self::part(audio).await?);
                if !t.prompt.is_empty() {
                    form = form.text("prompt", t.prompt.clone());
                }
                if let Some(v) = t.temperature {
                    form = form.text("temperature", v.to_string());
                }
                self.json(
                    self.client
                        .post("https://api.openai.com/v1/audio/transcriptions")
                        .bearer_auth(key)
                        .multipart(form),
                    "transcribing",
                )
                .await?
            }
            // OpenAI-compatible multipart endpoint; the model id names the upstream provider.
            "openrouter" => {
                let mut form = Form::new()
                    .text("model", t.model.clone())
                    .text("response_format", "json")
                    .text("language", "en")
                    .part("file", Self::part(audio).await?);
                if m.context_field == Some("keyterms") {
                    for term in context_terms(t) {
                        form = form.text("keyterms[]", term.to_owned());
                    }
                } else if !t.prompt.is_empty() {
                    form = form.text("prompt", t.prompt.clone());
                }
                if let Some(v) = t.temperature {
                    form = form.text("temperature", v.to_string());
                }
                self.json(
                    self.client
                        .post("https://openrouter.ai/api/v1/audio/transcriptions")
                        .bearer_auth(key)
                        .multipart(form),
                    "transcribing",
                )
                .await?
            }
            "elevenlabs" => {
                let mut form = Form::new()
                    .text("model_id", t.model.clone())
                    .text("language_code", "eng")
                    .text("diarize", "false")
                    .text("tag_audio_events", "false")
                    .part("file", Self::part(audio).await?);
                for term in context_terms(t) {
                    form = form.text("keyterms", term.to_owned());
                }
                if let Some(v) = t.temperature {
                    form = form.text("temperature", v.to_string());
                }
                self.json(
                    self.client
                        .post("https://api.elevenlabs.io/v1/speech-to-text")
                        .header("xi-api-key", key)
                        .multipart(form),
                    "transcribing",
                )
                .await?
            }
            "deepgram" => {
                let mut req = self
                    .client
                    .post("https://api.deepgram.com/v1/listen")
                    .query(&[
                        ("model", t.model.as_str()),
                        ("language", "en"),
                        ("punctuate", "true"),
                        ("diarize", "false"),
                        ("multichannel", "false"),
                    ])
                    .header("Authorization", format!("Token {key}"))
                    .header("Content-Type", audio.mime)
                    .header("Content-Length", audio.bytes)
                    .body(Self::body(audio).await?);
                for term in context_terms(t) {
                    req = req.query(&[("keyterm", term)]);
                }
                self.json(req, "transcribing").await?
            }
            "assemblyai" => {
                let remote_id = if let Some(id) = &j.remote_id {
                    id.clone()
                } else {
                    let upload = self
                        .json(
                            self.client
                                .post("https://api.assemblyai.com/v2/upload")
                                .header("authorization", &key)
                                .header("Content-Type", "application/octet-stream")
                                .header("Content-Length", audio.bytes)
                                .body(Self::body(audio).await?),
                            "transcribing",
                        )
                        .await?;
                    let url = upload
                        .get("upload_url")
                        .and_then(Value::as_str)
                        .filter(|s| {
                            s.starts_with("https://cdn.assemblyai.com/")
                                || s.starts_with("https://storage.assemblyai.com/")
                        })
                        .ok_or_else(|| {
                            AppError::new(
                                "transcribing",
                                "malformed",
                                "Provider returned an invalid upload reference.",
                            )
                        })?;
                    let mut submission = json!({"audio_url":url,"speech_models":[t.model],"language_code":"en","speaker_labels":false,"punctuate":true,"format_text":true});
                    if !t.prompt.trim().is_empty() {
                        submission["prompt"] = json!(t.prompt);
                    }
                    let request = self
                        .client
                        .post("https://api.assemblyai.com/v2/transcript")
                        .header("authorization", &key)
                        .json(&submission);
                    let submitted = self.json(request, "transcribing").await?;
                    let id = submitted
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| {
                            s.len() <= 150
                                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                        })
                        .ok_or_else(|| {
                            AppError::new(
                                "transcribing",
                                "malformed",
                                "Provider returned an invalid job identifier.",
                            )
                        })?
                        .to_owned();
                    remote(id.clone())?;
                    id
                };
                if remote_id.is_empty()
                    || !remote_id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    return Err(AppError::input("Invalid saved remote job identifier."));
                }
                let deadline = tokio::time::Instant::now() + Duration::from_secs(1800);
                let mut failures = 0u32;
                let mut delay = 2;
                loop {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(AppError::new(
                            "transcribing",
                            "poll_timeout",
                            "Remote transcription is still pending. Resume it from history later.",
                        ));
                    }
                    let result = self
                        .json(
                            self.client
                                .get(format!(
                                    "https://api.assemblyai.com/v2/transcript/{remote_id}"
                                ))
                                .header("authorization", &key)
                                .timeout(Duration::from_secs(60)),
                            "transcribing",
                        )
                        .await;
                    match result {
                        Ok(v) => {
                            failures = 0;
                            match v["status"].as_str(){
Some("completed")=>break v,Some("error")=>return Err(AppError::new("transcribing","remote_failure","Remote transcription failed. Review the source audio and retry.")),Some("queued"|"processing")=>{
}
,_=>return Err(AppError::new("transcribing","malformed","Remote job status is invalid."))}
                        }
                        Err(e) => {
                            if !["transport", "timeout", "rate_limit", "provider_unavailable"]
                                .contains(&e.category.as_str())
                                || failures >= 3
                            {
                                return Err(e);
                            }
                            failures += 1;
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(if failures > 0 { 60 } else { delay }))
                        .await;
                    delay = (delay * 2).min(15);
                }
            }
            _ => return Err(AppError::input("Unsupported transcription provider.")),
        };
        extract_transcript(&value, &t.provider)
    }
}
pub fn extract_transcript(v: &Value, provider: &str) -> Result<String> {
    let text = if provider == "deepgram" {
        v.pointer("/results/channels/0/alternatives/0/transcript")
    } else {
        v.get("text")
    };
    let text = text.and_then(Value::as_str).ok_or_else(|| {
        AppError::new(
            "transcribing",
            "malformed",
            "Provider returned no valid transcript field.",
        )
    })?;
    if text.trim().is_empty() {
        return Err(AppError::new(
            "transcribing",
            "no_speech",
            "No speech detected. Original audio is retained.",
        ));
    }
    Ok(text.to_owned())
}
fn origin(provider: &str) -> Option<&'static str> {
    match provider {
        "openai" => Some("https://api.openai.com/"),
        "openrouter" => Some("https://openrouter.ai/"),
        "anthropic" => Some("https://api.anthropic.com/"),
        "elevenlabs" => Some("https://api.elevenlabs.io/"),
        "deepgram" => Some("https://api.deepgram.com/"),
        "assemblyai" => Some("https://api.assemblyai.com/"),
        _ => None,
    }
}
/// The OpenAI Responses endpoint for providers that speak it; `None` means Anthropic Messages.
fn responses_endpoint(provider: &str) -> Option<&'static str> {
    match provider {
        "openai" => Some("https://api.openai.com/v1/responses"),
        "openrouter" => Some("https://openrouter.ai/api/v1/responses"),
        _ => None,
    }
}
pub fn transform_request(input: &str, p: &Preset) -> Result<Value> {
    let user = p.render(input)?;
    let m = model(&p.provider, &p.model, "transformation")?;
    // UTF-8 byte count is a conservative token upper bound; do not silently shorten input.
    let input_budget = (p.system.len() + user.len()) as u32;
    let effort = p.reasoning.as_deref().unwrap_or(m.default_reasoning);
    let reserve: u32 = match effort {
        "none" | "off" => 0,
        "high" | "xhigh" | "max" => 32_768,
        _ => 8192,
    };
    let output_budget = (input.len() as u32)
        .saturating_add(1024)
        .max(4096)
        .saturating_add(reserve);
    if output_budget > m.output
        || input_budget > m.context.saturating_sub(m.output)
        || input_budget.saturating_add(output_budget) > m.context
    {
        return Err(AppError::new("transforming","context_limit","Text is too large for this model's conservative input/output budget. Select a model with larger limits."));
    }
    let mut v = if responses_endpoint(&p.provider).is_some() {
        json!({
        "model":p.model,"instructions":p.system,"input":user,"max_output_tokens":output_budget,"reasoning":{
        "effort":effort}
        ,"store":false}
        )
    } else {
        json!({
        "model":p.model,"system":p.system,"messages":[{
        "role":"user","content":user}
        ],"max_tokens":output_budget}
        )
    };
    if p.provider == "anthropic" {
        v["thinking"] = if effort == "off" {
            json!({"type":if p.model == "claude-sonnet-5-5" {"between_tools"} else {"disabled"}})
        } else {
            json!({"type":"adaptive"})
        };
        v["output_config"] = json!({"effort":if effort=="off" {"low"} else {effort}});
    }
    if let Some(t) = p.temperature {
        v["temperature"] = json!(t);
    }
    Ok(v)
}
#[async_trait]
impl TransformationProvider for Providers {
    async fn transform(&self, input: &str, p: &Preset) -> Result<String> {
        let body = transform_request(input, p)?;
        let key = self.keys.get(&p.provider)?;
        let req = if let Some(endpoint) = responses_endpoint(&p.provider) {
            self.client.post(endpoint).bearer_auth(key)
        } else {
            self.client
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
        };
        let v = self
            .json(
                req.timeout(Duration::from_secs(600)).json(&body),
                "transforming",
            )
            .await?;
        extract_transform(&v, &p.provider)
    }
}
pub fn extract_transform(v: &Value, provider: &str) -> Result<String> {
    let mut text = String::new();
    let bad = || {
        AppError::new("transforming","incomplete_output","Provider output was incomplete, refused, or malformed. Previously saved text is preserved.")
    };
    if responses_endpoint(provider).is_some() {
        if v["status"] != "completed" || !v["incomplete_details"].is_null() {
            return Err(bad());
        }
        let items = v["output"].as_array().ok_or_else(bad)?;
        for item in items {
            if item["type"] == "message" {
                if item["status"].as_str().is_some_and(|s| s != "completed") {
                    return Err(bad());
                }
                for c in item["content"].as_array().ok_or_else(bad)? {
                    if c["type"] != "output_text" {
                        return Err(bad());
                    }
                    text.push_str(c["text"].as_str().ok_or_else(bad)?);
                }
            } else if item["type"] != "reasoning" {
                return Err(bad());
            }
        }
    } else {
        if v["stop_reason"] != "end_turn" {
            return Err(bad());
        }
        for c in v["content"].as_array().ok_or_else(bad)? {
            if c["type"] == "thinking" || c["type"] == "redacted_thinking" {
                continue;
            }
            if c["type"] != "text" {
                return Err(bad());
            }
            text.push_str(c["text"].as_str().ok_or_else(bad)?);
        }
    }
    if text.trim().is_empty() {
        return Err(bad());
    }
    Ok(text)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_partial_or_empty() {
        for v in [
            json!({
            "status":"incomplete","output":[]}
            ),
            json!({
            "status":"completed","output":[{
            "type":"message","content":[{
            "type":"refusal"}
            ]}
            ]}
            ),
            json!({
            "status":"completed","output":[]}
            ),
        ] {
            assert!(extract_transform(&v, "openai").is_err());
        }
        assert!(extract_transform(
            &json!({
            "stop_reason":"max_tokens","content":[{
            "type":"text","text":"cut"}
            ]}
            ),
            "anthropic"
        )
        .is_err());
    }
    #[test]
    fn preserves_plain_text() {
        assert_eq!(
            extract_transform(
                &json!({
                "status":"completed","output":[{
                "type":"message","status":"completed","content":[{
                "type":"output_text","text":"<script> **literal**"}
                ]}
                ]}
                ),
                "openai"
            )
            .unwrap(),
            "<script> **literal**"
        );
    }
    #[test]
    fn thinking_serialization_and_legacy_presets_obey_model_capabilities() {
        let mut legacy = serde_json::to_value(Preset::seed()).unwrap();
        legacy.as_object_mut().unwrap().remove("reasoning");
        let old: Preset = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            transform_request("hello", &old).unwrap()["reasoning"]["effort"],
            "none"
        );
        for model in crate::domain::catalog()
            .into_iter()
            .filter(|m| m.stage == "transformation")
        {
            for effort in &model.reasoning {
                let mut preset = Preset::seed();
                preset.provider = model.provider.into();
                preset.model = model.id.into();
                preset.reasoning = Some((*effort).into());
                let request = transform_request("A short transcript.", &preset).unwrap();
                if responses_endpoint(model.provider).is_some() {
                    assert_eq!(request["reasoning"]["effort"], *effort);
                    assert_eq!(request["store"], false);
                } else {
                    let kind = if *effort == "off" {
                        if model.id == "claude-sonnet-5-5" {
                            "between_tools"
                        } else {
                            "disabled"
                        }
                    } else {
                        "adaptive"
                    };
                    assert_eq!(request["thinking"]["type"], kind);
                    assert_eq!(
                        request["output_config"]["effort"],
                        if *effort == "off" { "low" } else { effort }
                    );
                }
                let budget = request[if responses_endpoint(model.provider).is_some() {
                    "max_output_tokens"
                } else {
                    "max_tokens"
                }]
                .as_u64()
                .unwrap();
                assert!(budget <= u64::from(model.output));
                if !matches!(*effort, "none" | "off") {
                    assert!(budget > 8192);
                }
            }
        }
        let mut preset = Preset::seed();
        preset.model = "gpt-6.1-sol".into();
        preset.reasoning = Some("none".into());
        assert!(preset.validate().is_err());
        preset.model = "gpt-6-luna".into();
        preset.reasoning = Some("high".into());
        preset.temperature = Some(1.);
        assert!(preset.validate().is_err());
        preset.reasoning = Some("none".into());
        assert!(preset.validate().is_ok());
    }
    #[test]
    fn openrouter_transformations_use_the_responses_shape() {
        let mut preset = Preset::seed();
        preset.provider = "openrouter".into();
        preset.model = "openai/gpt-6.2-sol".into();
        preset.reasoning = Some("low".into());
        let request = transform_request("hello", &preset).unwrap();
        assert_eq!(request["model"], "openai/gpt-6.2-sol");
        assert_eq!(request["reasoning"]["effort"], "low");
        // OpenRouter's Responses API is stateless and rejects stored responses.
        assert_eq!(request["store"], false);
        let done = json!({"status":"completed","output":[{"type":"message","status":"completed",
            "content":[{"type":"output_text","text":"Clean."}]}]});
        assert_eq!(extract_transform(&done, "openrouter").unwrap(), "Clean.");
        // Luna keeps its temperature range behind the vendor prefix; direct ids are not accepted.
        let luna = model("openrouter", "openai/gpt-6-luna", "transformation").unwrap();
        assert_eq!(luna.temperature, Some([0., 2.]));
        preset.model = "gpt-6.1-sol".into();
        assert!(preset.validate().is_err());
    }
    #[test]
    fn openrouter_transcription_follows_each_models_vocabulary_rules() {
        assert_eq!(
            extract_transcript(&json!({"text":"hi","usage":{"seconds":1}}), "openrouter").unwrap(),
            "hi"
        );
        let mut t = Settings::default().transcription;
        t.provider = "openrouter".into();
        t.prompt = "one two three four five six".into();
        // Scribe takes key terms of at most five words; the OpenAI models take a free-form prompt.
        t.model = "elevenlabs/scribe-v2".into();
        assert!(validate_context(&t).is_err());
        t.model = "openai/whisper-1".into();
        assert!(validate_context(&t).is_ok());
    }
    #[test]
    fn model_parameters() {
        let p = Preset::seed();
        let v = transform_request("hello", &p).unwrap();
        assert!(v.get("temperature").is_none());
        assert_eq!(v["reasoning"]["effort"], "none");
        assert!(transform_request(&"a".repeat(130_000), &p).is_err());
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    struct Keys;
    impl CredentialStore for Keys {
        fn get(&self, _: &str) -> Result<String> {
            Ok("test-key".into())
        }
        fn set(&self, _: &str, _: &str) -> Result<()> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<()> {
            Ok(())
        }
    }
    async fn server(status: u16, body: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = [0; 4096];
            let _ = socket.read(&mut bytes).await;
            let response=format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{body}",body.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        format!("http://{address}")
    }
    #[tokio::test]
    async fn an_early_connection_carries_no_key_and_is_reused_by_the_request() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        // One accepted connection serves both requests; a second one would never be answered.
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            for answer in [
                "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}",
            ] {
                let mut bytes = [0; 4096];
                let read = socket.read(&mut bytes).await.unwrap();
                seen.push(String::from_utf8_lossy(&bytes[..read]).to_lowercase());
                socket.write_all(answer.as_bytes()).await.unwrap();
            }
            seen
        });
        let p = Providers::new(Arc::new(Keys)).unwrap();
        p.open(&url).await;
        let request = p.client.post(&url).bearer_auth("test-key");
        let request = request.timeout(Duration::from_secs(5));
        p.json(request, "transforming").await.unwrap();
        let seen = server.await.unwrap();
        assert!(seen[0].starts_with("head / ") && !seen[0].contains("test-key"));
        assert!(seen[1].starts_with("post / ") && seen[1].contains("test-key"));
        for provider in crate::credentials::PROVIDERS {
            assert!(origin(provider).is_some_and(|url| url.starts_with("https://")));
        }
    }
    #[test]
    fn identifies_credit_failure_and_redacts_key() {
        let error = http_failure("ElevenLabs", "transcribing", reqwest::StatusCode::UNAUTHORIZED,
            br#"{"detail":{"status":"quota_exceeded","message":"Insufficient credits for key test-key"}}"#,
            &["test-key".into()]);
        assert_eq!(error.category, "quota");
        for expected in [
            "Transcription",
            "ElevenLabs",
            "401 Unauthorized",
            "quota_exceeded",
            "Insufficient credits",
            "[redacted]",
        ] {
            assert!(error.message.contains(expected), "{}", error.message);
        }
        assert!(!error.message.contains("test-key"));
        let error = http_failure(
            "Anthropic",
            "transforming",
            reqwest::StatusCode::FORBIDDEN,
            br#"{"error":{"type":"permission_error","message":"Model access denied"}}"#,
            &[],
        );
        assert!(error.message.contains("Transformation · Anthropic"));
        assert!(error.message.contains("403 Forbidden"));
        assert!(error.message.contains("Model access denied"));
    }
    #[tokio::test]
    async fn preserves_status_for_oversized_error_body() {
        let p = Providers::new(Arc::new(Keys)).unwrap();
        let body = Box::leak(
            format!(r#"{{"error":{{"message":"{}"}}}}"#, "x".repeat(17000)).into_boxed_str(),
        );
        let url = server(401, body).await;
        let error = p.json(p.client.get(url), "transcribing").await.unwrap_err();
        assert!(error.message.contains("401 Unauthorized"));
        assert!(error.message.len() < 400);
    }
    #[tokio::test]
    async fn categorizes_http_errors_without_echoing_body_or_credentials() {
        let p = Providers::new(Arc::new(Keys)).unwrap();
        for (code, category) in [
            (401, "authentication"),
            (403, "authentication"),
            (413, "size"),
            (429, "rate_limit"),
            (500, "provider_unavailable"),
            (404, "unsupported_request"),
        ] {
            let url = server(code, "secret-key private transcript").await;
            let e = p.json(p.client.get(url), "transcribing").await.unwrap_err();
            assert_eq!(e.category, category);
            assert!(!e.message.contains("secret-key"));
            assert!(!e.message.contains("private transcript"));
        }
    }
    #[tokio::test]
    async fn rejects_malformed_json_and_accepts_structured_success() {
        let p = Providers::new(Arc::new(Keys)).unwrap();
        let url = server(200, "not-json").await;
        assert_eq!(
            p.json(p.client.get(url), "transforming")
                .await
                .unwrap_err()
                .category,
            "malformed"
        );
        let url = server(200, "{\"text\":\"speech\"}").await;
        let v = p.json(p.client.get(url), "transcribing").await.unwrap();
        assert_eq!(extract_transcript(&v, "openai").unwrap(), "speech");
    }
}
