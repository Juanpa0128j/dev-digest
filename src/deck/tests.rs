use std::path::Path;

use super::*;

#[test]
fn json_deck_reads_name_and_cards() {
    let deck = parse_json(
        r#"{"deck":"rust","cards":[{"prompt":"What is a move?","answer":"Ownership transfer"}]}"#,
        "fallback".to_string(),
    )
    .unwrap();
    assert_eq!(deck.name, "rust");
    assert_eq!(deck.cards.len(), 1);
    assert_eq!(deck.cards[0].track, "rust");
    assert_eq!(deck.cards[0].prompt, "What is a move?");
}

#[test]
fn json_array_is_accepted() {
    let deck = parse_json(
        r#"[{"prompt":"Q1","answer":"A1"},{"prompt":"","answer":"skip"}]"#,
        "deck".to_string(),
    )
    .unwrap();
    assert_eq!(deck.cards.len(), 1);
    assert_eq!(deck.name, "deck");
}

#[test]
fn csv_skips_header_and_handles_quotes() {
    let deck = parse_rows(
        "prompt,answer\n\"What is, really?\",\"A \"\"quoted\"\" answer\"\n\nSecond,Third\n",
        ',',
        "deck".to_string(),
    );
    assert_eq!(deck.cards.len(), 2);
    assert_eq!(deck.cards[0].prompt, "What is, really?");
    assert_eq!(deck.cards[0].answer, "A \"quoted\" answer");
    assert_eq!(deck.cards[1].answer, "Third");
}

#[test]
fn tsv_is_split_on_tabs() {
    let deck = parse_rows("Q\tA\n", '\t', "deck".to_string());
    assert_eq!(deck.cards.len(), 1);
    assert_eq!(deck.cards[0].answer, "A");
}

#[test]
fn anki_html_is_flattened() {
    let deck = parse_rows(
        "front,back\n<b>Borrowing</b>,<div>One&nbsp;mutable ref</div>\n",
        ',',
        "deck".to_string(),
    );
    assert_eq!(deck.cards[0].prompt, "Borrowing");
    assert_eq!(deck.cards[0].answer, "One mutable ref");
}

#[test]
fn code_generics_survive_html_flattening() {
    let deck = parse_rows(
        "front,back\nWhat is Vec<T>?,a < b and -> move\n",
        ',',
        "deck".to_string(),
    );
    assert_eq!(deck.cards[0].prompt, "What is Vec<T>?");
    assert_eq!(deck.cards[0].answer, "a < b and -> move");
}

#[test]
fn unknown_extension_is_rejected() {
    let err = parse(Path::new("deck.xlsx")).unwrap_err();
    assert!(err.contains("unsupported"), "{err}");
}

#[test]
fn markdown_deck_reads_cards_and_track() {
    let text = "---\nname: Rust Flashcards\n---\n\n---\n\nWhat is `cargo new`?\n\n. . .\n\n```sh\ncargo new hello\n```\n\n---\n\nSecond?\n\n. . .\n\nSecond answer.\n";
    let deck = parse_markdown(text, "fallback".to_string());
    assert_eq!(deck.name, "Rust Flashcards");
    assert_eq!(deck.cards.len(), 2);
    assert_eq!(deck.cards[0].track, "rust");
    assert_eq!(deck.cards[0].prompt, "What is cargo new?");
    assert_eq!(deck.cards[0].answer, "cargo new hello");
    assert_eq!(deck.cards[1].answer, "Second answer.");
}

#[test]
fn markdown_skips_incomplete_blocks() {
    let text =
        "---\nname: C Flashcards\n---\n\n---\n\nno separator here\n\n---\n\nQ\n\n. . .\n\nA\n";
    let deck = parse_markdown(text, "x".to_string());
    assert_eq!(deck.cards.len(), 1);
    assert_eq!(deck.cards[0].prompt, "Q");
    assert_eq!(deck.cards[0].track, "c");
}

#[test]
fn markdown_preserves_code_indentation() {
    let text = "---\nname: C Flashcards\n---\n\n---\n\nQ\n\n. . .\n\n```c\nint main() {\n  return 0;\n}\n```\n";
    let deck = parse_markdown(text, "c".to_string());
    assert_eq!(deck.cards[0].answer, "int main() {\n  return 0;\n}");
}

#[test]
fn markdown_split_ignores_a_corrupted_fence() {
    let text = "---\nname: X Flashcards\n---\n\n---\n\nQ1\n\n```text\ntree\n```gration.rs\n```\n\n. . .\n\nA1\n\n---\n\nQ2\n\n. . .\n\nA2\n";
    let deck = parse_markdown(text, "x".to_string());
    assert_eq!(deck.cards.len(), 2);
    assert_eq!(deck.cards[1].prompt, "Q2");
}
