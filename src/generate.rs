//! Card generation: provider config, prompt, validation.
//!
//! Two providers share one pipeline. `openai_compatible` posts to a chat
//! completions endpoint; `opencode` asks the local OpenCode server for text via
//! its CLI. Both produce a string that goes through the same strict validation
//! before anything becomes a `Lesson`.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;

use crate::corpus::{Lesson, Question, Snippet, valid_track};
use crate::state::{AppState, now_ms};
use crate::store::{KnownCard, short_hash};

mod client;

pub const DEFAULT_TOPICS: [&str; 6] = ["rust", "c", "cpp", "agents", "swe", "architecture"];
pub(super) const SYSTEM: &str = "You write spaced-repetition cards for a working \
software engineer. You are precise, use current stable versions, and never invent APIs.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    OpenAiCompatible,
    OpenCode,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai_compatible",
            Self::OpenCode => "opencode",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => Some(Self::OpenAiCompatible),
            "opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub provider: Provider,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub session: String,
    pub topics: Vec<String>,
    pub per_batch: u32,
}

/// What the settings page sees. The key is reduced to a boolean.
#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub topics: Vec<String>,
    pub per_batch: u32,
    pub has_key: bool,
}

#[derive(Debug, Default, Deserialize)]
pub struct SettingsInput {
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub topics: Option<Vec<String>>,
    #[serde(default, alias = "per_day")]
    pub per_batch: Option<u32>,
    #[serde(default)]
    pub clear_key: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub requested: u32,
    pub inserted: usize,
    pub pending: u64,
}

#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub stats: Stats,
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct FileConfig {
    provider: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    session: Option<String>,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default, alias = "per_day")]
    per_batch: Option<u32>,
}

pub fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("DEVDIGEST_GENERATOR_CONFIG").filter(|dir| !dir.is_empty())
    {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("omarchy/devdigest/generator.json")
}

/// `None` means no usable provider: no file, or an OpenAI-compatible file with
/// no key. That is not an error; the rest of the plugin keeps working.
pub fn load_from(path: &Path) -> Result<Option<Config>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    warn_if_readable(path);
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let file: FileConfig =
        serde_json::from_str(&text).map_err(|err| format!("invalid {}: {err}", path.display()))?;

    let provider = match file.provider.as_deref() {
        Some(value) => {
            Provider::parse(value).ok_or_else(|| format!("unknown provider '{value}'"))?
        }
        None => Provider::OpenAiCompatible,
    };

    let model = std::env::var("DEVDIGEST_LLM_MODEL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or(file.model)
        .unwrap_or_else(|| "gpt-4.1-mini".to_string());
    let topics = topics_or_default(file.topics);
    let per_batch = file.per_batch.unwrap_or(6).clamp(1, 30);

    match provider {
        Provider::OpenCode => {
            if model.trim().is_empty() {
                return Err("opencode provider needs a model id".to_string());
            }
            let api_key = std::env::var("DEVDIGEST_LLM_API_KEY")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .or(file.api_key)
                .unwrap_or_default();
            if api_key.trim().is_empty() {
                return Ok(None);
            }
            Ok(Some(Config {
                provider,
                base_url: client::opencode_base(),
                model,
                api_key,
                session: file.session.unwrap_or_else(|| session_for(path)),
                topics,
                per_batch,
            }))
        }
        Provider::OpenAiCompatible => {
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
            validate_base_url(&base_url)?;
            Ok(Some(Config {
                provider,
                base_url: base_url.trim_end_matches('/').to_string(),
                model,
                api_key,
                session: String::new(),
                topics,
                per_batch,
            }))
        }
    }
}

pub fn view(config: Option<&Config>) -> SettingsView {
    match config {
        Some(config) => SettingsView {
            provider: config.provider.as_str().to_string(),
            base_url: config.base_url.clone(),
            model: config.model.clone(),
            topics: config.topics.clone(),
            per_batch: config.per_batch,
            has_key: !config.api_key.is_empty(),
        },
        None => SettingsView {
            provider: Provider::OpenAiCompatible.as_str().to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4.1-mini".to_string(),
            topics: DEFAULT_TOPICS
                .iter()
                .map(|topic| topic.to_string())
                .collect(),
            per_batch: 6,
            has_key: false,
        },
    }
}

/// Merge a settings form into a config. A blank `api_key` keeps the current
/// key; `clear_key` is only meaningful for the OpenAI-compatible provider.
pub fn apply(current: Option<&Config>, input: SettingsInput) -> Result<Config, String> {
    let provider = match input.provider.as_deref() {
        Some(value) => {
            Provider::parse(value).ok_or_else(|| format!("unknown provider '{value}'"))?
        }
        None => current
            .map(|config| config.provider)
            .unwrap_or(Provider::OpenAiCompatible),
    };
    let topics = match input.topics {
        Some(topics) => sanitize_topics(topics)?,
        None => current
            .map(|config| config.topics.clone())
            .unwrap_or_else(|| {
                DEFAULT_TOPICS
                    .iter()
                    .map(|topic| topic.to_string())
                    .collect()
            }),
    };
    let per_batch = input
        .per_batch
        .or_else(|| current.map(|config| config.per_batch))
        .unwrap_or(6)
        .clamp(1, 30);
    let model = input
        .model
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| current.map(|config| config.model.clone()))
        .unwrap_or_else(|| "gpt-4.1-mini".to_string());

    match provider {
        Provider::OpenCode => {
            let api_key = resolve_key(current, input.api_key.as_deref(), input.clear_key)?;
            if model.trim().is_empty() {
                return Err("a model id is required".to_string());
            }
            Ok(Config {
                provider,
                base_url: client::opencode_base(),
                model,
                api_key,
                session: current
                    .map(|config| config.session.clone())
                    .unwrap_or_default(),
                topics,
                per_batch,
            })
        }
        Provider::OpenAiCompatible => {
            let base_url = input
                .base_url
                .map(|value| value.trim().trim_end_matches('/').to_string())
                .filter(|value| !value.is_empty())
                .or_else(|| current.map(|config| config.base_url.clone()))
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string());
            validate_base_url(&base_url)?;

            let api_key = resolve_key(current, input.api_key.as_deref(), input.clear_key)?;
            Ok(Config {
                provider,
                base_url,
                model,
                api_key,
                session: String::new(),
                topics,
                per_batch,
            })
        }
    }
}

pub fn save_to(path: &Path, config: &Config) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    let value = match config.provider {
        Provider::OpenCode => serde_json::json!({
            "provider": config.provider.as_str(),
            "model": config.model,
            "api_key": config.api_key,
            "session": config.session,
            "topics": config.topics,
            "per_batch": config.per_batch,
        }),
        Provider::OpenAiCompatible => serde_json::json!({
            "provider": config.provider.as_str(),
            "base_url": config.base_url,
            "model": config.model,
            "api_key": config.api_key,
            "topics": config.topics,
            "per_batch": config.per_batch,
        }),
    };
    let text = serde_json::to_string_pretty(&value).map_err(|err| err.to_string())?;
    let tmp = path.with_extension("json.tmp");
    write_private(&tmp, &text)?;
    std::fs::rename(&tmp, path).map_err(|err| format!("cannot replace {}: {err}", path.display()))
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    file.write_all(text.as_bytes())
        .map_err(|err| format!("cannot write {}: {err}", path.display()))
}

fn warn_if_readable(path: &Path) {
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

fn resolve_key(
    current: Option<&Config>,
    supplied: Option<&str>,
    clear: bool,
) -> Result<String, String> {
    let supplied = supplied
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let key = match supplied {
        Some(key) => key,
        None if clear => return Err("an API key is required for this provider".to_string()),
        None => current
            .map(|config| config.api_key.clone())
            .unwrap_or_default(),
    };
    if key.is_empty() {
        return Err("an API key is required for this provider".to_string());
    }
    Ok(key)
}

/// Stable per-install routing id for OpenCode Go.
pub(crate) fn session_for(path: &Path) -> String {
    format!("devdigest-{}", short_hash(&path.display().to_string()))
}

fn validate_base_url(value: &str) -> Result<(), String> {
    let url = url::Url::parse(value).map_err(|_| "base URL is not a valid URL".to_string())?;
    if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback(&url)) {
        return Err("base URL must be https (http only for localhost)".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("base URL must not contain credentials".to_string());
    }
    Ok(())
}

/// `localhost`, any 127.0.0.0/8 address, or any IPv6 loopback.
fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain
            .trim_end_matches('.')
            .eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn topics_or_default(topics: Vec<String>) -> Vec<String> {
    let topics: Vec<String> = topics
        .into_iter()
        .map(|topic| topic.trim().to_lowercase())
        .filter(|topic| valid_track(topic))
        .collect();
    if topics.is_empty() {
        DEFAULT_TOPICS
            .iter()
            .map(|topic| topic.to_string())
            .collect()
    } else {
        topics
    }
}

fn sanitize_topics(topics: Vec<String>) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for topic in topics {
        let topic = topic.trim().to_lowercase();
        if topic.is_empty() {
            continue;
        }
        if !valid_track(&topic) {
            return Err(format!("'{topic}' is not a valid topic slug"));
        }
        if seen.insert(topic.clone()) {
            out.push(topic);
        }
    }
    if out.is_empty() {
        return Err("at least one topic is required".to_string());
    }
    if out.len() > 8 {
        out.truncate(8);
    }
    Ok(out)
}

/// One retry on a malformed reply: chat models occasionally drop a comma or an
/// escape, and a fresh sample is cheaper than failing the whole job. Transport
/// errors are not retried.
///
/// `known` is every card already on disk. Its prompts are used two ways: cards
/// that come back as repeats of any of them are dropped, and a short list of
/// non-imported prompts goes into the user message as "do not repeat these".
/// If a reply is nothing but repeats, it is sampled once more.
pub async fn request(
    client: &reqwest::Client,
    config: &Config,
    topic: &str,
    count: u32,
    known: &[KnownCard],
) -> Result<Vec<Lesson>, String> {
    let avoid = avoid_lines(known, topic);
    let seen: HashSet<String> = known
        .iter()
        .map(|card| normalize_prompt(&card.prompt))
        .collect();

    let mut error = String::new();
    for attempt in 0..2 {
        let completion = client::text(client, config, topic, count, &avoid).await?;
        match parse_cards(topic, &completion.content) {
            Ok(cards) if cards.is_empty() => {
                tracing::warn!(topic, attempt, "the reply held no valid cards");
                error = "the model returned no valid cards".to_string();
            }
            Ok(cards) => {
                let total = cards.len();
                let fresh = fresh_cards(cards, &seen);
                if !fresh.is_empty() {
                    if fresh.len() < total {
                        tracing::info!(
                            topic,
                            dropped = total - fresh.len(),
                            "dropped cards that repeated the library"
                        );
                    }
                    return Ok(fresh);
                }
                tracing::warn!(topic, attempt, "the reply only repeated existing cards");
                error = "the model only repeated cards already in the library".to_string();
            }
            Err(reason) => {
                tracing::warn!(topic, attempt, %reason, "discarding a malformed reply");
                error = if completion.truncated {
                    format!(
                        "{reason}; the model stopped at the token limit, so lower cards per batch"
                    )
                } else {
                    reason
                };
            }
        }
    }
    Err(error)
}

/// A short "already covered" list for the user message. Same track only,
/// imported decks excluded (their text stays local), and capped so the prompt
/// stays cheap.
fn avoid_lines(known: &[KnownCard], topic: &str) -> Vec<String> {
    known
        .iter()
        .filter(|card| card.track == topic && card.origin != "import")
        .take(20)
        .map(|card| {
            format!(
                "- {}: {}",
                shorten(&card.concept, 50),
                shorten(&card.prompt, 90)
            )
        })
        .collect()
}

fn shorten(value: &str, max: usize) -> String {
    let mut out: String = value.chars().take(max).collect();
    if value.chars().count() > max {
        out.push('…');
    }
    out
}

/// Drop cards whose question is already in the library. Punctuation and case
/// do not make a card new.
fn fresh_cards(cards: Vec<Lesson>, seen: &HashSet<String>) -> Vec<Lesson> {
    cards
        .into_iter()
        .filter(|card| !seen.contains(&normalize_prompt(&card.question.prompt)))
        .collect()
}

/// Comparison key for prompts: lowercase words, no punctuation, single spaces.
/// `+` and `#` stay because they separate C from C++ and C#.
pub(crate) fn normalize_prompt(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '+' || ch == '#' {
                ch
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The user message. Kept here so both providers send identical instructions.
pub(super) fn prompt(topic: &str, count: u32, avoid: &[String]) -> String {
    let guidance = topic_guidance(topic);
    let existing = if avoid.is_empty() {
        String::new()
    } else {
        format!(
            "The user already has these cards. Do not repeat them or ask the same thing in \
             different words; pick something they have not seen:\n{}\n",
            avoid.join("\n")
        )
    };
    format!(
        "Write {count} cards about {topic}.\n\
         {existing}\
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
    )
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
    let raw = parse_raw(content)?;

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

/// Tolerant read of model output: prose or fences around the payload, a wrapped
/// `{"cards":[...]}`, a bare object, and one broken card inside an otherwise
/// good batch are all things models actually send.
fn parse_raw(content: &str) -> Result<Vec<RawCard>, String> {
    let candidates = json_candidates(content, 64);
    if candidates.is_empty() {
        return Err("the model returned no complete JSON value".to_string());
    }

    let mut empty: Option<Vec<RawCard>> = None;
    let mut failure: Option<(usize, serde_json::Error, &str)> = None;
    for json in &candidates {
        match serde_json::from_str::<Payload>(json) {
            Ok(Payload::Wrapped { cards }) | Ok(Payload::Bare(cards)) => {
                if !cards.is_empty() {
                    return Ok(cards);
                }
                empty.get_or_insert(cards);
            }
            Err(error) => {
                let wider = failure.as_ref().is_none_or(|(len, _, _)| json.len() > *len);
                if wider {
                    failure = Some((json.len(), error, json));
                }
            }
        }
    }

    // The array did not parse, but individual cards may have. Keep those and
    // let the rest of the batch go; one bad comma should not cost the batch.
    let salvaged: Vec<RawCard> = candidates
        .iter()
        .filter_map(|json| serde_json::from_str::<RawCard>(json).ok())
        .collect();
    if !salvaged.is_empty() {
        return Ok(salvaged);
    }
    if let Some(cards) = empty {
        return Ok(cards);
    }

    let (_, error, json) = failure.expect("candidates are non-empty and none parsed");
    Err(format!("invalid card JSON: {error}{}", near(json, &error)))
}

/// Balanced `[...]` / `{...}` slices, in the order they appear. String-aware so
/// brackets inside a lesson body do not end a candidate early.
fn json_candidates(content: &str, limit: usize) -> Vec<&str> {
    let bytes = content.as_bytes();
    let mut found = Vec::new();
    for start in 0..bytes.len() {
        if !matches!(bytes[start], b'[' | b'{') {
            continue;
        }
        if let Some(end) = balanced_end(bytes, start) {
            found.push(&content[start..=end]);
            if found.len() == limit {
                break;
            }
        }
    }
    found
}

fn balanced_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut closers: Vec<u8> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match *byte {
            b'"' => in_string = true,
            b'[' => closers.push(b']'),
            b'{' => closers.push(b'}'),
            b']' | b'}' => {
                if closers.pop() != Some(*byte) {
                    return None;
                }
                if closers.is_empty() {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// A short, single-line excerpt around the parse failure so the error shown in
/// the panel says something a person can act on.
fn near(json: &str, error: &serde_json::Error) -> String {
    let mut start = error.column().saturating_sub(1).min(json.len());
    while start > 0 && !json.is_char_boundary(start) {
        start -= 1;
    }
    start = start.saturating_sub(50);
    let mut end = (error.column() + 50).min(json.len());
    while end < json.len() && !json.is_char_boundary(end) {
        end += 1;
    }
    let excerpt: String = json[start..end]
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    format!(" near \"…{excerpt}…\"")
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

/// Consume generation jobs one at a time. A failure is logged and the next job
/// still runs, so one bad topic cannot wedge the queue.
pub fn spawn(state: Arc<AppState>, mut rx: UnboundedReceiver<()>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match state.claim_generation(now_ms()) {
                Ok(Some(job)) => {
                    let id = job.id;
                    match state.run_generation(job).await {
                        Ok(outcome) => {
                            if let Err(error) = state.finish_generation(
                                id,
                                outcome.stats.inserted,
                                outcome.error.as_deref(),
                                now_ms(),
                            ) {
                                tracing::warn!(%error, "cannot finish generation job");
                            }
                            tracing::info!(
                                job = id,
                                requested = outcome.stats.requested,
                                inserted = outcome.stats.inserted,
                                pending = outcome.stats.pending,
                                "generated cards"
                            );
                        }
                        Err(error) => {
                            if let Err(finish) =
                                state.finish_generation(id, 0, Some(&error), now_ms())
                            {
                                tracing::warn!(%finish, "cannot finish generation job");
                            }
                            tracing::warn!(job = id, %error, "generation failed");
                        }
                    }
                }
                Ok(None) => {
                    if rx.recv().await.is_none() {
                        break;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "cannot claim generation job");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests;
