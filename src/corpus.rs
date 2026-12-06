//! Corpus parsing and validation.
//!
//! One lesson per Markdown file: YAML front matter, then a plain-text body.
//! A bad file is reported and skipped; it never aborts the rest of the load.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

pub const MAX_BODY_WORDS: usize = 180;
pub const MIN_BODY_WORDS: usize = 60;

/// A track is a slug, not a fixed enum: authored lessons and imported decks may
/// add c, cpp, agents, architecture and anything else.
pub(crate) fn valid_track(track: &str) -> bool {
    !track.is_empty()
        && track.len() <= 32
        && track
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub lang: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    #[serde(rename = "type")]
    pub kind: String,
    pub prompt: String,
    #[serde(deserialize_with = "deserialize_options")]
    pub options: Vec<String>,
    pub answer: i64,
    pub explain: String,
}

/// YAML reads `- Fails: moved` as a one-entry mapping. The corpus format means
/// it as one option, so accept both shapes and join the mapping back together.
fn deserialize_options<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Item {
        Text(String),
        Mapping(std::collections::BTreeMap<String, String>),
    }

    let items = Vec::<Item>::deserialize(deserializer)?;
    items
        .into_iter()
        .map(|item| match item {
            Item::Text(text) => Ok(text),
            Item::Mapping(map) if map.len() == 1 => {
                let (key, value) = map.into_iter().next().expect("length checked");
                Ok(format!("{key}: {value}"))
            }
            Item::Mapping(_) => Err(serde::de::Error::custom(
                "an option mapping must have exactly one key",
            )),
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
struct FrontMatter {
    id: String,
    track: String,
    concept: String,
    source: String,
    snippet: Snippet,
    question: Question,
}

/// A validated lesson. The body is plain text and the source keeps its URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub id: String,
    pub track: String,
    pub concept: String,
    pub source: String,
    pub body: String,
    pub snippet: Snippet,
    pub question: Question,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusError {
    pub path: PathBuf,
    pub message: String,
}

impl std::fmt::Display for CorpusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

impl std::error::Error for CorpusError {}

/// A lesson together with the file it came from, so the store can hash the bytes.
#[derive(Debug, Clone)]
pub struct ParsedFile {
    pub path: PathBuf,
    pub lesson: Lesson,
}

/// Walk `*.md` under `dir`, parse every file, and drop duplicate ids (first wins).
/// Walk order is sorted by path so repeated loads are deterministic.
pub fn load_files(dir: &Path) -> (Vec<ParsedFile>, Vec<CorpusError>) {
    let mut files = Vec::new();
    let mut errors = Vec::new();

    for entry in WalkDir::new(dir).follow_links(false) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                let path = err
                    .path()
                    .map_or_else(|| dir.to_path_buf(), Path::to_path_buf);
                errors.push(CorpusError {
                    path,
                    message: format!("cannot walk corpus: {err}"),
                });
                continue;
            }
        };
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        match parse_file(path) {
            Ok(lesson) => files.push(ParsedFile {
                path: path.to_path_buf(),
                lesson,
            }),
            Err(err) => errors.push(err),
        }
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));

    let mut seen: HashMap<String, PathBuf> = HashMap::new();
    let mut unique = Vec::with_capacity(files.len());
    for file in files {
        if let Some(first) = seen.get(&file.lesson.id) {
            errors.push(CorpusError {
                path: file.path.clone(),
                message: format!(
                    "duplicate id '{}' (already defined in {})",
                    file.lesson.id,
                    first.display()
                ),
            });
        } else {
            seen.insert(file.lesson.id.clone(), file.path.clone());
            unique.push(file);
        }
    }

    (unique, errors)
}

/// Convenience wrapper when the file paths are not needed.
#[allow(dead_code)]
pub fn load(dir: &Path) -> (Vec<Lesson>, Vec<CorpusError>) {
    let (files, errors) = load_files(dir);
    (files.into_iter().map(|file| file.lesson).collect(), errors)
}

pub fn parse_file(path: &Path) -> Result<Lesson, CorpusError> {
    let bytes = std::fs::read(path).map_err(|err| CorpusError {
        path: path.to_path_buf(),
        message: format!("cannot read file: {err}"),
    })?;
    let text = String::from_utf8(bytes).map_err(|_| CorpusError {
        path: path.to_path_buf(),
        message: "file is not valid UTF-8".to_string(),
    })?;
    parse_str(&text).map_err(|message| CorpusError {
        path: path.to_path_buf(),
        message,
    })
}

pub fn parse_str(text: &str) -> Result<Lesson, String> {
    let (front, body) = split_front_matter(text)?;
    let front: FrontMatter =
        serde_yaml_ng::from_str(front).map_err(|err| format!("invalid front matter: {err}"))?;
    let body = body.trim().to_string();
    validate(&front, &body)?;
    Ok(Lesson {
        id: front.id,
        track: front.track,
        concept: front.concept,
        source: front.source,
        body,
        snippet: front.snippet,
        question: front.question,
    })
}

/// Split the leading `---` delimited block from the body.
fn split_front_matter(text: &str) -> Result<(&str, &str), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut pos = 0;
    let mut open = None;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        if content == "---" {
            match open {
                None => open = Some(pos + line.len()),
                Some(start) => {
                    let body_start = pos + line.len();
                    return Ok((&text[start..pos], &text[body_start..]));
                }
            }
        }
        pos += line.len();
    }
    Err(if open.is_some() {
        "front matter is not closed by a second --- line".to_string()
    } else {
        "missing front matter (expected --- on the first line)".to_string()
    })
}

fn validate(front: &FrontMatter, body: &str) -> Result<(), String> {
    if !valid_track(&front.track) {
        return Err(format!(
            "track '{}' must be a lowercase slug of 1-32 characters (a-z, 0-9, -, _)",
            front.track
        ));
    }
    let prefix = format!("{}.", front.track);
    if !front.id.starts_with(&prefix) || front.id.len() == prefix.len() {
        return Err(format!(
            "id '{}' must be '{}<slug>' with a non-empty slug",
            front.id, prefix
        ));
    }
    if front.concept.trim().is_empty() {
        return Err("concept must not be empty".to_string());
    }
    if !front.source.starts_with("https://") {
        return Err(format!(
            "source '{}' must start with https://",
            front.source
        ));
    }
    if front.snippet.lang.trim().is_empty() {
        return Err("snippet.lang must not be empty".to_string());
    }
    let lines = front.snippet.code.lines().count();
    if lines > 20 {
        return Err(format!("snippet.code has {lines} lines; the limit is 20"));
    }
    let chars = front.snippet.code.chars().count();
    if chars > 800 {
        return Err(format!("snippet.code has {chars} chars; the limit is 800"));
    }
    if front.question.kind != "choice" {
        return Err(format!(
            "question.type '{}' must be 'choice'",
            front.question.kind
        ));
    }
    if front.question.prompt.chars().count() > 160 {
        return Err("question.prompt exceeds 160 chars".to_string());
    }
    if front.question.options.len() != 4 {
        return Err(format!(
            "question.options must have exactly 4 entries (got {})",
            front.question.options.len()
        ));
    }
    for (index, option) in front.question.options.iter().enumerate() {
        let chars = option.chars().count();
        if chars > 90 {
            return Err(format!(
                "question.options[{index}] has {chars} chars; the limit is 90"
            ));
        }
    }
    if !(0..4).contains(&front.question.answer) {
        return Err(format!(
            "question.answer {} is not a valid index into 4 options",
            front.question.answer
        ));
    }
    let words = body.split_whitespace().count();
    if !(MIN_BODY_WORDS..=MAX_BODY_WORDS).contains(&words) {
        return Err(format!(
            "body has {words} words; expected {MIN_BODY_WORDS}..={MAX_BODY_WORDS}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(words: usize) -> String {
        (0..words)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn lesson_text(id: &str, body: &str) -> String {
        format!(
            "---\n\
             id: {id}\n\
             track: rust\n\
             concept: Test concept\n\
             source: https://example.com/doc\n\
             snippet:\n\
             \x20 lang: rust\n\
             \x20 code: |\n\
             \x20   let x = 1;\n\
             question:\n\
             \x20 type: choice\n\
             \x20 prompt: Which option is right?\n\
             \x20 options:\n\
             \x20   - First\n\
             \x20   - Second\n\
             \x20   - Third\n\
             \x20   - Fourth\n\
             \x20 answer: 1\n\
             \x20 explain: Because it is.\n\
             ---\n\
             {body}\n"
        )
    }

    #[test]
    fn parses_a_valid_lesson() {
        let lesson = parse_str(&lesson_text("rust.valid", &body(80))).unwrap();
        assert_eq!(lesson.id, "rust.valid");
        assert_eq!(lesson.track, "rust");
        assert_eq!(lesson.question.answer, 1);
        assert_eq!(lesson.snippet.lang, "rust");
    }

    #[test]
    fn missing_field_is_an_error() {
        let text = lesson_text("rust.valid", &body(80)).replace("concept: Test concept\n", "");
        let err = parse_str(&text).unwrap_err();
        assert!(err.contains("missing field `concept`"), "{err}");
    }

    #[test]
    fn bad_answer_index_is_an_error() {
        let text = lesson_text("rust.valid", &body(80)).replace("answer: 1", "answer: 4");
        let err = parse_str(&text).unwrap_err();
        assert!(err.contains("question.answer"), "{err}");
    }

    #[test]
    fn duplicate_id_keeps_the_first_file() {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("rust");
        std::fs::create_dir_all(&track).unwrap();
        std::fs::write(track.join("a.md"), lesson_text("rust.same", &body(80))).unwrap();
        std::fs::write(track.join("b.md"), lesson_text("rust.same", &body(90))).unwrap();

        let (files, errors) = load_files(dir.path());
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path.file_name().unwrap(), "a.md");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("duplicate id"));
        assert!(errors[0].path.ends_with("b.md"));
    }

    #[test]
    fn body_too_short_is_an_error() {
        let err = parse_str(&lesson_text("rust.short", &body(59))).unwrap_err();
        assert!(err.contains("body has 59 words"), "{err}");
    }

    #[test]
    fn body_too_long_is_an_error() {
        let err = parse_str(&lesson_text("rust.long", &body(181))).unwrap_err();
        assert!(err.contains("body has 181 words"), "{err}");
    }
}
