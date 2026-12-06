use super::*;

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
        "choices": [{"message": {"content": "[{\"ok\":true}]"}}]
    })
    .to_string();
    assert_eq!(content_of(&body).unwrap(), "[{\"ok\":true}]");
}

#[test]
fn a_response_without_choices_is_an_error() {
    assert!(content_of(r#"{"choices":[]}"#).is_err());
}
