//! Reading `--import` files: a JSON or CSV/TSV deck of recall cards.
//!
//! Plain text only. Anki-style CSV exports carry HTML in their fields, so tags
//! are stripped and entities decoded before the card is stored.

use std::path::Path;

use serde::Deserialize;

use crate::store::RecallDraft;

#[derive(Debug)]
pub struct Deck {
    pub name: String,
    pub cards: Vec<RecallDraft>,
}

#[derive(Deserialize)]
struct JsonDeck {
    #[serde(default)]
    deck: Option<String>,
    cards: Vec<JsonCard>,
}

#[derive(Deserialize)]
struct JsonCard {
    prompt: String,
    answer: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    concept: Option<String>,
}

pub fn parse(path: &Path) -> Result<Deck, String> {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("import")
        .to_string();
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "json" | "csv" | "tsv" | "txt" | "md" | "markdown"
    ) {
        return Err(format!(
            "unsupported import format '{extension}': use .json, .csv, .tsv or .md"
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    match extension.as_str() {
        "json" => parse_json(&text, name),
        "csv" => Ok(parse_rows(&text, ',', name)),
        "md" | "markdown" => Ok(parse_markdown(&text, name)),
        _ => Ok(parse_rows(&text, '\t', name)),
    }
}

fn parse_json(text: &str, name: String) -> Result<Deck, String> {
    let parsed: JsonDeck = match serde_json::from_str(text) {
        Ok(deck) => deck,
        Err(object_error) => {
            let cards: Vec<JsonCard> =
                serde_json::from_str(text).map_err(|_| format!("invalid JSON: {object_error}"))?;
            JsonDeck { deck: None, cards }
        }
    };
    let name = parsed.deck.unwrap_or(name);
    let cards = parsed
        .cards
        .into_iter()
        .filter_map(|card| to_draft(card, &name))
        .collect();
    Ok(Deck { name, cards })
}

fn to_draft(card: JsonCard, deck: &str) -> Option<RecallDraft> {
    let prompt = clean(&card.prompt);
    let answer = clean(&card.answer);
    if prompt.is_empty() || answer.is_empty() {
        return None;
    }
    Some(RecallDraft {
        prompt,
        answer,
        source: card.source.unwrap_or_default(),
        track: deck.to_string(),
        concept: card
            .concept
            .map(|value| clean(&value))
            .filter(|value| !value.is_empty())
            .unwrap_or_default(),
    })
}

fn parse_rows(text: &str, delimiter: char, name: String) -> Deck {
    let mut cards = Vec::new();
    for (index, row) in rows(text, delimiter).into_iter().enumerate() {
        if row.len() < 2 {
            continue;
        }
        if index == 0 && is_header(&row) {
            continue;
        }
        let prompt = clean(&row[0]);
        let answer = clean(&row[1]);
        if prompt.is_empty() || answer.is_empty() {
            continue;
        }
        cards.push(RecallDraft {
            prompt,
            answer,
            source: row.get(2).map(|value| clean(value)).unwrap_or_default(),
            track: name.clone(),
            concept: String::new(),
        });
    }
    Deck { name, cards }
}

fn is_header(row: &[String]) -> bool {
    matches!(
        row[0].trim().to_ascii_lowercase().as_str(),
        "prompt" | "front" | "question" | "term"
    )
}

/// The `Coding-Flashcards` shape: YAML frontmatter with a `name`, then cards
/// separated by `---`, each split into question and answer by a `. . .` line.
/// Fences are not used for splitting: one upstream card has a corrupted closing
/// fence, and no card contains a `---` line of its own.
fn parse_markdown(text: &str, name: String) -> Deck {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut name = name;
    if lines.first().is_some_and(|line| line.trim() == "---")
        && let Some(end) = lines
            .iter()
            .skip(1)
            .position(|line| line.trim() == "---")
            .map(|index| index + 1)
    {
        for line in &lines[1..end] {
            if let Some(value) = line.trim().strip_prefix("name:") {
                name = value.trim().to_string();
            }
        }
        lines = lines[end + 1..].to_vec();
    }

    let mut cards = Vec::new();
    let track = track_name(&name);
    let mut block: Vec<&str> = Vec::new();
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in lines {
        if line.trim() == "---" {
            blocks.push(std::mem::take(&mut block));
        } else {
            block.push(line);
        }
    }
    blocks.push(block);

    for block in blocks {
        let Some(split) = block.iter().position(|line| line.trim() == ". . .") else {
            continue;
        };
        let prompt = clean_markdown(&block[..split].join("\n"));
        let answer = clean_markdown(&block[split + 1..].join("\n"));
        if prompt.is_empty() || answer.is_empty() {
            continue;
        }
        cards.push(RecallDraft {
            prompt,
            answer,
            source: String::new(),
            track: track.clone(),
            concept: String::new(),
        });
    }
    Deck { name, cards }
}

/// "Rust Flashcards" becomes the `rust` track; an unfamiliar name is kept.
fn track_name(name: &str) -> String {
    let trimmed = name.trim();
    let trimmed = trimmed
        .strip_suffix(" Flashcards")
        .unwrap_or(trimmed)
        .trim();
    if trimmed.is_empty() {
        name.trim().to_lowercase()
    } else {
        trimmed.to_lowercase()
    }
}

/// Keep line breaks (code answers need them), drop fence markers, inline
/// backticks and bold markers, and collapse runs of blank lines.
fn clean_markdown(text: &str) -> String {
    let mut kept = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            continue;
        }
        kept.push_str(line.trim_end());
        kept.push('\n');
    }
    let kept = kept.replace('`', "").replace("**", "");

    let mut out = String::new();
    let mut blank = false;
    for line in kept.lines() {
        if line.trim().is_empty() {
            if blank {
                continue;
            }
            blank = true;
        } else {
            blank = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

/// RFC 4180 enough for deck exports: doubled quotes escape a quote, and a
/// quoted field may contain the delimiter or a newline.
fn rows(input: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.trim().is_empty() => {
                field.clear();
                quoted = true;
            }
            _ if ch == delimiter => row.push(std::mem::take(&mut field)),
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\r' => {}
            _ => field.push(ch),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn clean(value: &str) -> String {
    let raw = if value.contains('<') {
        strip_tags(value)
    } else {
        value.to_string()
    };
    let decoded = html_escape::decode_html_entities(&raw);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Tags that Anki exports actually use. Anything else stays literal, so
/// `Vec<T>`, `a < b` and `->` survive an import unchanged.
const HTML_TAGS: [&str; 29] = [
    "a",
    "b",
    "i",
    "p",
    "br",
    "div",
    "span",
    "ul",
    "ol",
    "li",
    "strong",
    "em",
    "code",
    "pre",
    "img",
    "table",
    "tr",
    "td",
    "th",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "sup",
    "sub",
    "blockquote",
    "font",
];

fn strip_tags(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match tag_at(after) {
            Some((name, consumed)) if HTML_TAGS.contains(&name.as_str()) => {
                out.push(' ');
                rest = &after[consumed..];
            }
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The lowercased tag name and the bytes consumed up to and including `>`.
fn tag_at(after: &str) -> Option<(String, usize)> {
    let bytes = after.as_bytes();
    let mut index = usize::from(bytes.first() == Some(&b'/'));
    let start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_alphabetic) {
        index += 1;
    }
    if index == start {
        return None;
    }
    let name = after[start..index].to_ascii_lowercase();
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'>' => return Some((name, index + 1)),
            b'<' => return None,
            _ => index += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests;
