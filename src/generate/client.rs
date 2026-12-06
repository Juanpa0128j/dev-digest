//! Provider transports. Both providers speak OpenAI chat-completions; OpenCode
//! just adds the routing session header their Go endpoint asks for.

use std::time::Duration;

use super::{Config, Provider, SYSTEM, prompt};

const OPENCODE_BASE: &str = "https://opencode.ai/inference/go/openai/v1";

pub(super) fn opencode_base() -> String {
    std::env::var("DEVDIGEST_OPENCODE_BASE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| OPENCODE_BASE.to_string())
        .trim_end_matches('/')
        .to_string()
}

/// Model text plus why it stopped. `truncated` means the reply hit the token
/// limit, which is the usual reason a JSON array ends mid-card.
pub(super) struct Completion {
    pub content: String,
    pub truncated: bool,
}

pub(super) async fn text(
    client: &reqwest::Client,
    config: &Config,
    topic: &str,
    count: u32,
    avoid: &[String],
) -> Result<Completion, String> {
    let url = chat_url(config)?;
    let body = serde_json::json!({
        "model": config.model,
        "temperature": 0.4,
        "max_tokens": max_tokens(count),
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": prompt(topic, count, avoid)},
        ],
    })
    .to_string();

    let mut request = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", config.api_key))
        .header("Content-Type", "application/json")
        .timeout(Duration::from_secs(120))
        .body(body);
    if config.provider == Provider::OpenCode {
        request = request.header("x-opencode-session", &config.session);
    }

    let response = request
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
    content_of(&text)
}

/// Checked again here, not only when settings are saved: the provider base can
/// also arrive from a config file or an env override, and a key must never go
/// out over plaintext.
pub(super) fn chat_url(config: &Config) -> Result<String, String> {
    super::validate_base_url(&config.base_url)
        .map_err(|err| format!("refusing to send the key to {}: {err}", config.base_url))?;
    Ok(format!(
        "{}/chat/completions",
        config.base_url.trim_end_matches('/')
    ))
}

/// Enough room for one reasoning model pass plus the cards themselves. A card
/// runs 700-1000 tokens including reasoning, so leave headroom and let the
/// provider clamp it.
fn max_tokens(count: u32) -> u32 {
    (600 + count.saturating_mul(900)).min(8_000)
}

pub(super) fn content_of(body: &str) -> Result<Completion, String> {
    let parsed: ChatResponse =
        serde_json::from_str(body).map_err(|err| format!("invalid chat response: {err}"))?;
    let choice = parsed
        .choices
        .into_iter()
        .next()
        .ok_or_else(|| "the model returned no choices".to_string())?;
    Ok(Completion {
        truncated: choice.finish_reason.as_deref() == Some("length"),
        content: choice.message.content,
    })
}

#[derive(serde::Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(serde::Deserialize)]
struct Choice {
    message: Message,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(serde::Deserialize)]
struct Message {
    content: String,
}

fn truncate(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}
