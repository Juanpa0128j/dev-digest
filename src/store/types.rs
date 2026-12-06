//! Public store types.

use serde::Serialize;
use thiserror::Error;

use crate::corpus::{Lesson, Snippet};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("unknown card: {0}")]
    UnknownCard(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LoadStats {
    pub loaded: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub skipped: usize,
}

/// A card already stored, used to keep generation from repeating itself.
/// Includes pending and discarded cards: a rejected card should not return.
/// `origin` is `authored`, `generated`, `import` or `feed`; imported cards are
/// compared locally but never quoted to a provider.
#[derive(Debug, Clone)]
pub struct KnownCard {
    pub track: String,
    pub concept: String,
    pub prompt: String,
    pub origin: String,
}

/// Public card shape. Answer and explain are deliberately absent.
#[derive(Debug, Clone, Serialize)]
pub struct Card {
    pub id: String,
    pub track: String,
    pub concept: String,
    pub body: String,
    pub snippet: Snippet,
    pub question: PublicQuestion,
    pub source_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicQuestion {
    #[serde(rename = "type")]
    pub kind: String,
    pub prompt: String,
    pub options: Vec<String>,
}

impl Card {
    pub(super) fn from_lesson(lesson: &Lesson) -> Self {
        Self {
            id: lesson.id.clone(),
            track: lesson.track.clone(),
            concept: lesson.concept.clone(),
            body: lesson.body.clone(),
            snippet: lesson.snippet.clone(),
            question: PublicQuestion {
                kind: lesson.question.kind.clone(),
                prompt: lesson.question.prompt.clone(),
                options: lesson.question.options.clone(),
            },
            source_url: lesson.source.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NextLesson {
    pub card: Card,
    pub due: u64,
    pub new_remaining: u32,
}

/// A snapshot for the reader's j/k browsing: due reviews, then new cards.
#[derive(Debug, Clone)]
pub struct LessonQueue {
    pub cards: Vec<Card>,
    pub due: u64,
    pub new_remaining: u32,
}

/// One durable generation batch. The worker claims it from SQLite, so a shell
/// or daemon restart does not lose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationJob {
    pub id: i64,
    pub topics: Vec<String>,
    pub count: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct GenerationStatus {
    pub queued: u64,
    pub running: u64,
    pub generated_today: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct GradeResult {
    pub answer: i64,
    pub explain: String,
    pub due: u64,
    pub next_due_ms: i64,
    pub interval_days: i64,
    pub ease: f64,
}

/// The answer, for a reader that grades in a second step. Recording a review
/// stays in `grade`; revealing never mutates anything.
#[derive(Debug, Clone, Serialize)]
pub struct Reveal {
    pub answer: i64,
    pub explain: String,
}

/// One news row as the panel sees it. `age_sec` is computed per request.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub id: String,
    pub source: String,
    pub title: String,
    pub url: String,
    pub summary: String,
    pub published_at_ms: i64,
    pub age_sec: i64,
    pub weight: f64,
}

/// Per-source conditional-GET cache and scheduling state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceCache {
    pub id: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_fetch_ms: i64,
}

/// A claimed daily reminder: what to show when the reminder fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Reminder {
    pub due: u64,
    pub unread: u64,
}

/// Review activity for the dashboard's progress tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewStats {
    pub reviews_7d: u64,
    pub streak_days: u32,
}

/// Outcome of an import run. `skipped` counts duplicate or rejected cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ImportStats {
    pub imported: usize,
    pub skipped: usize,
}

/// A recall card before it is stored: a prompt, its answer, and where it came
/// from. Feed pills and imported decks both use this shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecallDraft {
    pub prompt: String,
    pub answer: String,
    pub source: String,
    pub track: String,
    pub concept: String,
}
