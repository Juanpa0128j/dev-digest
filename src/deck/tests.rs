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
