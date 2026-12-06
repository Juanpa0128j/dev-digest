//! Card generation through an OpenAI-compatible chat endpoint.
//!
//! The output is untrusted: every field is cleaned, bounded and checked before
//! it becomes a `Lesson`. Generated cards are stored pending, never scheduled,
//! until a human approves them in the inbox.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;

use crate::corpus::{Lesson, Question, Snippet, valid_track};
use crate::state::AppState;
use crate::store::short_hash;

pub const DEFAULT_TOPICS: [&str; 6] = ["rust", "c", "cpp", "agents", "swe", "architecture"];

#[derive(Debug, Clone)]
pub struct Config {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub topics: Vec<String>,
    pub per_day: u32,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub topics: Vec<String>,
    pub count: u32,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub requested: u32,
    pub inserted: usize,
    pub pending: u64,
}

#[derive(Deserialize)]
struct FileConfig {
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    #[serde(default)]
    topics: Vec<String>,
    per_day: Option<u32>,
}

/// Consume generation jobs one at a time. A failure is logged and the next job
/// still runs, so one bad topic cannot wedge the queue.
pub fn spawn(state: Arc<AppState>, mut rx: UnboundedReceiver<Job>) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            match state.run_generation(job).await {
                Ok(stats) => tracing::info!(
                    requested = stats.requested,
                    inserted = stats.inserted,
                    pending = stats.pending,
                    "generated cards"
                ),
                Err(error) => tracing::warn!(%error, "generation failed"),
            }
        }
    })
}

/// `None` means no key is configured, which is not an error: the rest of the
/// plugin must keep working. A malformed file is an error worth reporting.
pub fn load() -> Result<Option<Config>, String> {
    let path = config_path();
    let file = if path.is_file() {
        warn_if_readable(&path);
        let text = std::fs::read_to_string(&path)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        serde_json::from_str::<FileConfig>(&text)
            .map_err(|err| format!("invalid {}: {err}", path.display()))?
    } else {
        FileConfig {
            base_url: None,
            model: None,
            api_key: None,
            topics: Vec::new(),
            per_day: None,
        }
    };

    let api_key = std::env::var("DEVDIGEST_LLM_API_KEY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or(file.api_key)
        .unwrap_or_default();
    if api_key.trim().is_empty() {
        return Ok(None);
    }

    let base_url = std::env::var("DEVDIGEST_LLM_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or(file.base_url)
        .unwrap_or_else(|| "https://api.openai.com/v1".to_string());
    let model = std::env::var("DEVDIGEST_LLM_MODEL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or(file.model)
        .unwrap_or_else(|| "gpt-4.1-mini".to_string());

    let topics: Vec<String> = if file.topics.is_empty() {
        DEFAULT_TOPICS
            .iter()
            .map(|topic| topic.to_string())
            .collect()
    } else {
        file.topics
    }
    .into_iter()
    .map(|topic| topic.trim().to_lowercase())
    .filter(|topic| valid_track(topic))
    .collect();
    if topics.is_empty() {
        return Err("generator.json has no valid topics".to_string());
    }

    Ok(Some(Config {
        base_url: base_url.trim_end_matches('/').to_string(),
        model,
        api_key,
        topics,
        per_day: file.per_day.unwrap_or(6).clamp(1, 30),
    }))
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("omarchy/devdigest/generator.json")
}

fn warn_if_readable(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.permissions().mode() & 0o077 != 0
        {
            tracing::warn!(
                path = %path.display(),
                "generator.json is readable by other users; chmod 600 it"
            );
        }
    }
}

/// One topic, up to `count` cards. Errors carry enough context to log safely;
/// the key is never included.
pub async fn request(
    client: &reqwest::Client,
    config: &Config,
    topic: &str,
    count: u32,
) -> Result<Vec<Lesson>, String> {
    let url = format!("{}/chat/completions", config.base_url);
    let response = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", config.api_key))
        .header("Content-Type", "application/json")
        .timeout(Duration::from_secs(90))
        .body(request_body(&config.model, topic, count))
        .send()
        .await
        .map_err(|err| format!("request to {url} failed: {err}"))?;

    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|err| format!("cannot read the response: {err}"))?;
    if !status.is_success() {
        return Err(format!("{status}: {}", truncate(&text, 300)));
    }
    parse_cards(topic, &content_of(&text)?)
}

fn request_body(model: &str, topic: &str, count: u32) -> String {
    let system = "You write spaced-repetition cards for a working software engineer. \
                  You are precise, use current stable versions, and never invent APIs.";
    let guidance = topic_guidance(topic);
    let user = format!(
        "Write {count} cards about {topic}.\n\
         Return ONLY a JSON array, no prose and no code fences.\n\
         Each element has exactly these keys:\n\
         {{\"concept\":\"...\",\"body\":\"...\",\"prompt\":\"...\",\
         \"options\":[\"...\",\"...\",\"...\",\"...\"],\"answer\":0,\"explain\":\"...\"}}\n\
         Rules:\n\
         - body: 2 to 4 plain sentences that teach one idea. No markdown.\n\
         - prompt: one question, at most 140 characters, answerable from body.\n\
         - options: exactly 4, distinct, plausible, exactly one correct.\n\
         - answer: the 0-based index of the correct option.\n\
         - explain: 1 to 3 sentences on why the answer is right.\n\
         - {guidance}"
    );
    serde_json::json!({
        "model": model,
        "temperature": 0.4,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
    })
    .to_string()
}

fn topic_guidance(topic: &str) -> &'static str {
    match topic {
        "rust" => "Use current stable Rust; no nightly-only features.",
        "c" => "Use C17 or C23 and the standard library.",
        "cpp" => "Use C++20 or C++23 and the standard library.",
        "agents" => {
            "Cover LLM agents: tool use, planning, memory, evaluation; stay model-agnostic."
        }
        "swe" => "Cover general software engineering practice and trade-offs.",
        "architecture" => "Cover system design, scaling and trade-offs.",
        _ => "Stay within well-established, verifiable facts.",
    }
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: String,
}

fn content_of(body: &str) -> Result<String, String> {
    let parsed: ChatResponse =
        serde_json::from_str(body).map_err(|err| format!("invalid chat response: {err}"))?;
    parsed
        .choices
        .into_iter()
        .next()
        .map(|choice| choice.message.content)
        .ok_or_else(|| "the model returned no choices".to_string())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Payload {
    Wrapped { cards: Vec<RawCard> },
    Bare(Vec<RawCard>),
}

#[derive(Deserialize)]
struct RawCard {
    concept: String,
    body: String,
    prompt: String,
    options: Vec<String>,
    answer: i64,
    explain: String,
}

fn parse_cards(topic: &str, content: &str) -> Result<Vec<Lesson>, String> {
    let json = extract_json(content)?;
    let payload: Payload =
        serde_json::from_str(json).map_err(|err| format!("invalid card JSON: {err}"))?;
    let raw = match payload {
        Payload::Wrapped { cards } => cards,
        Payload::Bare(cards) => cards,
    };

    let mut cards = Vec::new();
    let mut seen = HashSet::new();
    for card in raw {
        match to_lesson(topic, card) {
            Ok(lesson) => {
                if seen.insert(lesson.question.prompt.to_lowercase()) {
                    cards.push(lesson);
                }
            }
            Err(reason) => tracing::debug!(topic, reason, "skipping a generated card"),
        }
    }
    Ok(cards)
}

fn extract_json(content: &str) -> Result<&str, String> {
    let start = content
        .find(['{', '['])
        .ok_or_else(|| "the model returned no JSON".to_string())?;
    let end = content
        .rfind(['}', ']'])
        .ok_or_else(|| "the model returned no JSON".to_string())?;
    if end <= start {
        return Err("the model returned no complete JSON value".to_string());
    }
    Ok(&content[start..=end])
}

fn to_lesson(topic: &str, raw: RawCard) -> Result<Lesson, String> {
    let concept = clean(&raw.concept);
    let body = clean(&raw.body);
    let prompt = clean(&raw.prompt);
    let explain = clean(&raw.explain);
    let options: Vec<String> = raw.options.iter().map(|option| clean(option)).collect();

    if concept.is_empty() || concept.chars().count() > 120 {
        return Err("concept is empty or too long".to_string());
    }
    let words = body.split_whitespace().count();
    if !(15..=160).contains(&words) {
        return Err(format!("body has {words} words"));
    }
    if prompt.chars().count() < 10 || prompt.chars().count() > 160 {
        return Err("prompt is outside 10-160 characters".to_string());
    }
    if options.len() != 4 {
        return Err("options must have exactly 4 entries".to_string());
    }
    let mut distinct = HashSet::new();
    for option in &options {
        if option.is_empty() || option.chars().count() > 90 {
            return Err("an option is empty or too long".to_string());
        }
        if !distinct.insert(option.to_lowercase()) {
            return Err("options are not distinct".to_string());
        }
    }
    if !(0..4).contains(&raw.answer) {
        return Err("answer is not an index into 4 options".to_string());
    }
    if explain.chars().count() < 10 || explain.chars().count() > 600 {
        return Err("explain is outside 10-600 characters".to_string());
    }

    Ok(Lesson {
        id: format!("gen:{}", short_hash(&format!("{topic}\n{prompt}"))),
        track: topic.to_string(),
        concept,
        source: String::new(),
        body,
        snippet: Snippet {
            lang: String::new(),
            code: String::new(),
        },
        question: Question {
            kind: "choice".to_string(),
            prompt,
            options,
            answer: raw.answer,
            explain,
        },
    })
}

fn clean(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('`', "")
        .replace("**", "")
}

fn truncate(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

#[cfg(test)]
mod tests;
