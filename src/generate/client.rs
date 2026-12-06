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

pub(super) async fn text(
    client: &reqwest::Client,
    config: &Config,
    topic: &str,
    count: u32,
) -> Result<String, String> {
    let url = format!("{}/chat/completions", config.base_url);
    let body = serde_json::json!({
        "model": config.model,
        "temperature": 0.4,
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": prompt(topic, count)},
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

pub(super) fn content_of(body: &str) -> Result<String, String> {
    let parsed: ChatResponse =
        serde_json::from_str(body).map_err(|err| format!("invalid chat response: {err}"))?;
    parsed
        .choices
        .into_iter()
        .next()
        .map(|choice| choice.message.content)
        .ok_or_else(|| "the model returned no choices".to_string())
}

#[derive(serde::Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(serde::Deserialize)]
struct Choice {
    message: Message,
}

#[derive(serde::Deserialize)]
struct Message {
    content: String,
}

fn truncate(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}
