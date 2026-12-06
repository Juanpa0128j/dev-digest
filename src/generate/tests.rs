use super::client::{chat_url, content_of, opencode_base};
use super::*;
use crate::store::KnownCard;
use std::collections::HashSet;
use std::path::Path;

fn config_with_base(base_url: &str) -> Config {
    Config {
        provider: Provider::OpenAiCompatible,
        base_url: base_url.to_string(),
        model: "m".to_string(),
        api_key: "k".to_string(),
        session: String::new(),
        topics: vec!["rust".to_string()],
        per_batch: 1,
    }
}

fn valid_card(prompt: &str) -> String {
    format!(
        r#"{{"concept":"Ownership","body":"Ownership is the rule that every value has one owner at a time. When the owner goes out of scope the value is dropped. Assigning a String moves it, so the old binding cannot be used afterwards. This is how Rust frees memory without a collector.","prompt":"{prompt}","options":["It is copied","It moves and the original is unusable","It becomes a reference","The program panics"],"answer":1,"explain":"Assigning a non-Copy value moves ownership, so the first binding is no longer usable."}}"#
    )
}

#[test]
fn parses_a_fenced_array_with_prose() {
    let content = format!(
        "Here you go:\n```json\n[{}]\n```",
        valid_card("What does assignment do?")
    );
    let cards = parse_cards("rust", &content).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].track, "rust");
    assert_eq!(cards[0].question.kind, "choice");
    assert_eq!(cards[0].question.answer, 1);
    assert!(cards[0].id.starts_with("gen:"));
}

#[test]
fn parses_a_wrapped_object() {
    let content = format!(
        r#"{{"cards":[{}]}}"#,
        valid_card("Why does ownership exist?")
    );
    let cards = parse_cards("rust", &content).unwrap();
    assert_eq!(cards.len(), 1);
}

#[test]
fn skips_invalid_cards_and_keeps_the_rest() {
    let bad = valid_card("Is this card bad?").replace(r#""answer":1"#, r#""answer":9"#);
    let content = format!("[{} , {}]", bad, valid_card("Is this card good?"));
    let cards = parse_cards("rust", &content).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].question.prompt, "Is this card good?");
}

#[test]
fn rejects_duplicate_options() {
    let bad = valid_card("Duplicate options?")
        .replace(r#""It becomes a reference""#, r#""It is copied""#);
    let content = format!("[{}]", bad);
    assert_eq!(parse_cards("rust", &content).unwrap().len(), 0);
}

#[test]
fn dedupes_within_one_response() {
    let content = format!(
        "[{}, {}]",
        valid_card("Same prompt?"),
        valid_card("Same prompt?")
    );
    assert_eq!(parse_cards("rust", &content).unwrap().len(), 1);
}

#[test]
fn missing_json_is_an_error() {
    assert!(parse_cards("rust", "no cards today").is_err());
}

#[test]
fn a_decoy_object_in_the_prose_is_skipped() {
    let content = format!(
        "Use the shape {{\"concept\":\"...\"}} like this:\n[{}]",
        valid_card("Which shape is this?")
    );
    let cards = parse_cards("rust", &content).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].question.prompt, "Which shape is this?");
}

#[test]
fn one_broken_card_does_not_lose_the_batch() {
    // A dropped comma after the options array is the common model slip.
    let broken = valid_card("Is this broken?").replace(r#"],"answer":1"#, r#"] "answer":1"#);
    let content = format!(
        "[{}, {}, {}]",
        valid_card("First good card?"),
        broken,
        valid_card("Last good card?")
    );
    let cards = parse_cards("rust", &content).unwrap();
    let prompts: Vec<&str> = cards
        .iter()
        .map(|card| card.question.prompt.as_str())
        .collect();
    assert_eq!(prompts, vec!["First good card?", "Last good card?"]);
}

#[test]
fn brackets_inside_a_body_do_not_end_the_payload() {
    let card = valid_card("Do brackets matter?").replace(
        "This is how Rust frees memory without a collector.",
        "Arrays like [1, 2] and structs like {x: 1} appear here.",
    );
    let cards = parse_cards("rust", &format!("[{}]", card)).unwrap();
    assert_eq!(cards.len(), 1);
}

#[test]
fn an_empty_array_is_not_an_error() {
    assert_eq!(parse_cards("rust", "[]").unwrap().len(), 0);
}

#[test]
fn a_broken_reply_names_the_place_it_failed() {
    let content = format!("[{}]", valid_card("Where did it break?").replace(",", " "));
    let error = parse_cards("rust", &content).unwrap_err();
    assert!(error.starts_with("invalid card JSON:"), "{error}");
    assert!(error.contains(" near \""), "{error}");
}

#[test]
fn prompt_normalization_ignores_case_and_punctuation() {
    assert_eq!(
        normalize_prompt("What does `take()` return?"),
        normalize_prompt("what does take return")
    );
    assert_ne!(
        normalize_prompt("What does take return?"),
        normalize_prompt("What does drop do?")
    );
    // C, C++ and C# must not collapse into one prompt.
    assert_ne!(
        normalize_prompt("What is C?"),
        normalize_prompt("What is C++?")
    );
    assert_ne!(
        normalize_prompt("What is C++?"),
        normalize_prompt("What is C#?")
    );
}

fn known_card(track: &str, concept: &str, prompt: &str) -> KnownCard {
    KnownCard {
        track: track.to_string(),
        concept: concept.to_string(),
        prompt: prompt.to_string(),
        origin: "generated".to_string(),
    }
}

fn imported_card(track: &str, concept: &str, prompt: &str) -> KnownCard {
    KnownCard {
        origin: "import".to_string(),
        ..known_card(track, concept, prompt)
    }
}

#[test]
fn the_prompt_lists_existing_cards_from_the_same_track() {
    let known = vec![
        known_card("rust", "Ownership", "Why does ownership exist?"),
        known_card("c", "Pointers", "What is a null pointer?"),
    ];
    let lines = avoid_lines(&known, "rust");
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("Ownership"));
    assert!(lines[0].contains("Why does ownership exist?"));
    assert!(avoid_lines(&known, "cpp").is_empty());
}

#[test]
fn imported_cards_are_not_quoted_in_requests() {
    let known = vec![
        imported_card("rust", "Ownership", "Why does ownership exist?"),
        known_card("rust", "Borrowing", "What does the borrow checker do?"),
    ];
    let lines = avoid_lines(&known, "rust");
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("Borrowing"));

    // The import still blocks a repeat locally; its text just never leaves.
    let cards = parse_cards(
        "rust",
        &format!("[{}]", valid_card("Why does ownership exist?")),
    )
    .unwrap();
    let seen: HashSet<String> = known
        .iter()
        .map(|card| normalize_prompt(&card.prompt))
        .collect();
    assert!(fresh_cards(cards, &seen).is_empty());
}

#[test]
fn repeats_of_known_prompts_are_dropped() {
    let content = format!(
        "[{}, {}]",
        valid_card("What does `take()` return?"),
        valid_card("What does drop do?")
    );
    let cards = parse_cards("rust", &content).unwrap();
    let seen: HashSet<String> = ["what does take return".to_string()].into_iter().collect();
    let fresh = fresh_cards(cards, &seen);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].question.prompt, "What does drop do?");
}

#[test]
fn ids_are_stable_per_topic_and_prompt() {
    let content = format!("[{}]", valid_card("Stable id?"));
    let first = parse_cards("rust", &content).unwrap().remove(0);
    let again = parse_cards("rust", &content).unwrap().remove(0);
    let other = parse_cards("c", &content).unwrap().remove(0);
    assert_eq!(first.id, again.id);
    assert_ne!(first.id, other.id);
}

#[test]
fn content_is_extracted_from_a_chat_response() {
    let body = serde_json::json!({
        "choices": [{"message": {"content": "[{\"ok\":true}]"}, "finish_reason": "stop"}]
    })
    .to_string();
    let completion = content_of(&body).unwrap();
    assert_eq!(completion.content, "[{\"ok\":true}]");
    assert!(!completion.truncated);
}

#[test]
fn a_length_stop_is_flagged_as_truncated() {
    let body = serde_json::json!({
        "choices": [{"message": {"content": "[{\"concept\":"}, "finish_reason": "length"}]
    })
    .to_string();
    assert!(content_of(&body).unwrap().truncated);
}

#[test]
fn a_response_without_choices_is_an_error() {
    assert!(content_of(r#"{"choices":[]}"#).is_err());
}

#[test]
fn settings_default_to_openai_without_a_key() {
    let view = view(None);
    assert_eq!(view.provider, "openai_compatible");
    assert!(!view.has_key);
}

#[test]
fn opencode_needs_a_key_and_a_model() {
    let no_key = apply(
        None,
        SettingsInput {
            provider: Some("opencode".to_string()),
            model: Some("deepseek-v4.1-flash".to_string()),
            ..Default::default()
        },
    );
    assert!(no_key.is_err());

    let config = apply(
        None,
        SettingsInput {
            provider: Some("opencode".to_string()),
            model: Some("deepseek-v4.1-flash".to_string()),
            api_key: Some("k".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(config.provider, Provider::OpenCode);
    assert_eq!(config.base_url, opencode_base());
    assert!(config.session.is_empty());
}

#[test]
fn sessions_are_stable_per_path() {
    let first = session_for(Path::new("/tmp/a"));
    assert_eq!(first, session_for(Path::new("/tmp/a")));
    assert_ne!(first, session_for(Path::new("/tmp/b")));
    assert!(first.starts_with("devdigest-"));
}

#[test]
fn openai_requires_a_key_and_https() {
    let missing = apply(
        None,
        SettingsInput {
            model: Some("m".to_string()),
            ..Default::default()
        },
    );
    assert!(missing.is_err());

    let remote_http = apply(
        None,
        SettingsInput {
            provider: Some("openai_compatible".to_string()),
            base_url: Some("http://example.com/v1".to_string()),
            model: Some("m".to_string()),
            api_key: Some("k".to_string()),
            ..Default::default()
        },
    );
    assert!(remote_http.is_err());

    let local_http = apply(
        None,
        SettingsInput {
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: Some("m".to_string()),
            api_key: Some("k".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(local_http.provider, Provider::OpenAiCompatible);
}

#[test]
fn local_http_endpoints_are_allowed() {
    for base in [
        "http://localhost:8080/v1",
        "http://localhost.:8080/v1",
        "http://127.0.0.1:8080/v1",
        "http://127.0.0.4:8080/v1",
        "http://[::1]:8080/v1",
        "https://api.example.com/v1",
    ] {
        assert!(chat_url(&config_with_base(base)).is_ok(), "{base}");
    }
}

#[test]
fn a_remote_http_endpoint_is_refused_at_send_time() {
    for base in [
        "http://example.com/v1",
        "http://10.0.0.5:8080/v1",
        "http://localhost.evil.com/v1",
        "http://127.0.0.1.nip.io/v1",
    ] {
        let error = chat_url(&config_with_base(base)).unwrap_err();
        assert!(
            error.contains("refusing to send the key"),
            "{base}: {error}"
        );
        assert!(error.contains("https"), "{base}: {error}");
    }
}

#[test]
fn base_urls_cannot_carry_credentials() {
    let error = chat_url(&config_with_base("https://user:pass@example.com/v1")).unwrap_err();
    assert!(error.contains("must not contain credentials"), "{error}");
}

#[test]
fn a_blank_key_keeps_the_current_one() {
    let current = Config {
        provider: Provider::OpenAiCompatible,
        base_url: "https://api.openai.com/v1".to_string(),
        model: "m".to_string(),
        api_key: "secret".to_string(),
        session: String::new(),
        topics: vec!["rust".to_string()],
        per_batch: 4,
    };
    let next = apply(
        Some(&current),
        SettingsInput {
            model: Some("m2".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(next.api_key, "secret");
    assert_eq!(next.model, "m2");
}

#[test]
fn saving_writes_a_private_file_and_reloads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("generator.json");
    let config = Config {
        provider: Provider::OpenCode,
        base_url: String::new(),
        model: "deepseek-v4.1-flash".to_string(),
        api_key: "k".to_string(),
        session: "devdigest-test".to_string(),
        topics: vec!["rust".to_string(), "c".to_string()],
        per_batch: 5,
    };
    save_to(&path, &config).unwrap();

    let loaded = load_from(&path).unwrap().unwrap();
    assert_eq!(loaded.provider, Provider::OpenCode);
    assert_eq!(loaded.model, config.model);
    assert_eq!(loaded.topics, config.topics);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
            0
        );
    }
}

#[test]
fn an_opencode_file_needs_a_key_to_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("generator.json");
    std::fs::write(
        &path,
        r#"{"provider":"opencode","model":"deepseek-v4.1-flash","topics":["rust"]}"#,
    )
    .unwrap();
    assert!(load_from(&path).unwrap().is_none());

    std::fs::write(
        &path,
        r#"{"provider":"opencode","model":"deepseek-v4.1-flash","api_key":"k","topics":["rust"]}"#,
    )
    .unwrap();
    let loaded = load_from(&path).unwrap().unwrap();
    assert_eq!(loaded.provider, Provider::OpenCode);
    assert!(loaded.session.starts_with("devdigest-"));
}
