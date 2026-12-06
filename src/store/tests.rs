//! Store tests, kept separate from the implementation files.

use super::schema::SCHEMA_V1;
use super::*;
use crate::corpus::{Lesson, Question, Snippet};
use crate::news::SourceSpec;
use crate::scheduler::Grade;
use std::path::PathBuf;

const LESSON: &str = include_str!("../../tests/fixtures/corpus/rust/alpha-lesson.md");
const SWE_LESSON: &str = include_str!("../../tests/fixtures/swe-lesson.md");
const NOW: i64 = 1_700_000_000_000;

fn corpus_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let track = dir.path().join("rust");
    std::fs::create_dir_all(&track).unwrap();
    std::fs::write(track.join("alpha-lesson.md"), LESSON).unwrap();
    dir
}

fn two_track_corpus() -> tempfile::TempDir {
    let dir = corpus_dir();
    let track = dir.path().join("swe");
    std::fs::create_dir_all(&track).unwrap();
    std::fs::write(track.join("gamma-lesson.md"), SWE_LESSON).unwrap();
    dir
}

#[test]
fn new_cards_alternate_between_tracks() {
    let dir = two_track_corpus();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();

    let first = store.next_card(3, NOW).unwrap().expect("first new card");
    assert_eq!(first.track, "rust");
    store.grade(&first.id, Grade::Good, 0, NOW).unwrap();

    let second = store.next_card(3, NOW).unwrap().expect("second new card");
    assert_eq!(second.track, "swe");
}

#[test]
fn new_cards_rotate_across_every_track() {
    let dir = two_track_corpus();
    let c_dir = dir.path().join("c");
    std::fs::create_dir_all(&c_dir).unwrap();
    let c_lesson = LESSON
        .replace("id: rust.alpha-lesson", "id: c.alpha-lesson")
        .replace("track: rust", "track: c");
    std::fs::write(c_dir.join("alpha-lesson.md"), c_lesson).unwrap();

    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();

    let mut seen = Vec::new();
    for _ in 0..3 {
        let card = store.next_card(3, NOW).unwrap().expect("new card");
        seen.push(card.track);
        store.grade(&card.id, Grade::Good, 0, NOW).unwrap();
    }
    seen.sort();
    assert_eq!(seen, vec!["c", "rust", "swe"]);
}

#[test]
fn loads_lessons_and_creates_schedules() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    let stats = store.load_corpus(dir.path()).unwrap();
    assert_eq!(
        stats,
        LoadStats {
            loaded: 1,
            added: 1,
            updated: 0,
            removed: 0,
            skipped: 0,
        }
    );
    assert_eq!(store.due_count(3, NOW).unwrap(), 1);
}

#[test]
fn reloading_unchanged_files_does_not_reset_schedules() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    store
        .grade("rust.alpha-lesson", Grade::Good, 1_000, NOW)
        .unwrap();
    let before = store.load_schedule("rust.alpha-lesson").unwrap().unwrap();
    assert_eq!(before.reps, 1);
    assert_eq!(before.interval_days, 1);

    let stats = store.load_corpus(dir.path()).unwrap();
    assert_eq!(stats.loaded, 1);
    assert_eq!(stats.added, 0);
    assert_eq!(stats.updated, 0);

    let after = store.load_schedule("rust.alpha-lesson").unwrap().unwrap();
    assert_eq!(after, before);
}

#[test]
fn removed_card_stops_appearing_but_keeps_history() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    store
        .grade("rust.alpha-lesson", Grade::Good, 1_000, NOW)
        .unwrap();

    std::fs::remove_file(dir.path().join("rust/alpha-lesson.md")).unwrap();
    let stats = store.load_corpus(dir.path()).unwrap();
    assert_eq!(stats.loaded, 0);
    assert_eq!(stats.removed, 1);
    assert!(store.next_card(3, NOW).unwrap().is_none());
    assert_eq!(store.due_count(3, NOW).unwrap(), 0);

    let schedules: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM schedule", [], |row| row.get(0))
        .unwrap();
    let reviews: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM reviews", [], |row| row.get(0))
        .unwrap();
    assert_eq!(schedules, 1);
    assert_eq!(reviews, 1);
}

#[test]
fn a_card_graded_again_returns_after_the_delay() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();

    let result = store
        .grade("rust.alpha-lesson", Grade::Again, 1_000, NOW)
        .unwrap();
    assert_eq!(result.interval_days, 0);
    assert_eq!(result.next_due_ms, NOW + 10 * 60 * 1000);

    let later = NOW + 11 * 60 * 1000;
    let card = store.next_card(3, later).unwrap().expect("lapsed card");
    assert_eq!(card.id, "rust.alpha-lesson");
}

#[test]
fn review_stats_counts_the_week_and_the_streak() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    assert_eq!(
        store.review_stats(NOW).unwrap(),
        ReviewStats {
            reviews_7d: 0,
            streak_days: 0
        }
    );

    store
        .grade("rust.alpha-lesson", Grade::Good, 0, NOW)
        .unwrap();
    let stats = store.review_stats(NOW + 1_000).unwrap();
    assert_eq!(stats.reviews_7d, 1);
    assert_eq!(stats.streak_days, 1);

    store
        .grade("rust.alpha-lesson", Grade::Good, 0, NOW + DAY_MS)
        .unwrap();
    let stats = store.review_stats(NOW + DAY_MS + 1_000).unwrap();
    assert_eq!(stats.reviews_7d, 2);
    assert_eq!(stats.streak_days, 2);
}

#[test]
fn reminder_claims_once_per_local_day() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();

    let first = store.claim_reminder(3, NOW).unwrap().expect("first claim");
    assert_eq!(first, Reminder { due: 1, unread: 0 });
    assert!(store.claim_reminder(3, NOW + 60_000).unwrap().is_none());
    assert!(store.claim_reminder(3, NOW + DAY_MS).unwrap().is_some());
}

#[test]
fn reminder_is_not_claimed_when_nothing_is_due() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    assert!(store.claim_reminder(0, NOW).unwrap().is_none());
}

#[test]
fn unknown_card_is_an_error() {
    let mut store = Store::open_in_memory().unwrap();
    let err = store
        .grade("rust.missing", Grade::Good, 0, NOW)
        .unwrap_err();
    assert!(matches!(err, StoreError::UnknownCard(_)));
}

#[test]
fn day_start_is_local_midnight() {
    let start = day_start_ms(NOW);
    assert!(start <= NOW);
    assert!(NOW - start < 2 * DAY_MS);
    assert_eq!(day_start_ms(start), start);
}

#[test]
fn a_missing_corpus_dir_is_not_an_error() {
    let mut store = Store::open_in_memory().unwrap();
    let stats = store
        .load_corpus(PathBuf::from("/no/such/corpus").as_path())
        .unwrap();
    assert_eq!(stats, LoadStats::default());
}

fn item(source: &str, n: u64, published_at_ms: i64) -> Item {
    Item {
        id: format!("{source}-{n:04}"),
        source: source.to_string(),
        title: format!("title {n}"),
        url: format!("https://example.com/{source}/{n}"),
        summary: format!("summary {n}"),
        published_at_ms,
        age_sec: 0,
        weight: 1.0,
    }
}

fn spec(id: &'static str, every_secs: i64) -> SourceSpec {
    SourceSpec {
        id,
        kind: "rss",
        url: "https://example.com/feed",
        every_secs,
        weight: 1.0,
    }
}

#[test]
fn schema_migrates_to_latest_version() {
    let store = Store::open_in_memory().unwrap();
    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 5);
    let sources: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM sources", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sources, 0);
}

#[test]
fn migrates_a_version_one_database_without_losing_cards() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA_V1).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    conn.execute(
        "INSERT INTO cards
         (id, track, concept, source_url, content_hash, lesson_json, active, updated_at_ms)
         VALUES ('rust.old', 'rust', 'Old', 'https://example.com', 'hash', '{}', 1, 1)",
        [],
    )
    .unwrap();

    let store = Store::from_conn(conn, false).unwrap();
    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 5);
    let cards: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cards, 1);
    let origin: String = store
        .conn
        .query_row(
            "SELECT origin FROM cards WHERE id = 'rust.old'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(origin, "authored");
    let items: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
        .unwrap();
    assert_eq!(items, 0);
}

#[test]
fn ingest_dedupes_by_id_and_updates_the_row() {
    let mut store = Store::open_in_memory().unwrap();
    let first = item("hn", 1, NOW);
    store
        .ingest(
            "hn",
            std::slice::from_ref(&first),
            Some("\"v1\""),
            None,
            NOW,
        )
        .unwrap();

    let mut updated = first.clone();
    updated.title = "renamed".to_string();
    updated.summary = "new summary".to_string();
    store
        .ingest("hn", &[updated], Some("\"v2\""), None, NOW + 1_000)
        .unwrap();

    let rows = store.list_items(10, NOW + 1_000).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, first.id);
    assert_eq!(rows[0].title, "renamed");
    assert_eq!(rows[0].summary, "new summary");

    let due = store.due_sources(&[spec("hn", 900)], NOW + 1_000).unwrap();
    assert!(due.is_empty());
}

#[test]
fn seen_survives_a_reingest() {
    let mut store = Store::open_in_memory().unwrap();
    let entry = item("hn", 1, NOW);
    store
        .ingest("hn", std::slice::from_ref(&entry), None, None, NOW)
        .unwrap();
    store.mark_seen(NOW + 1_000).unwrap();

    let mut updated = entry.clone();
    updated.title = "changed".to_string();
    store
        .ingest("hn", &[updated], None, None, NOW + 2_000)
        .unwrap();

    let seen: Option<i64> = store
        .conn
        .query_row(
            "SELECT seen_at_ms FROM items WHERE id = ?1",
            [&entry.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(seen, Some(NOW + 1_000));
}

#[test]
fn unread_counts_only_the_last_seven_days_until_marked() {
    let mut store = Store::open_in_memory().unwrap();
    let recent = vec![item("hn", 1, NOW - DAY_MS), item("hn", 2, NOW - 2 * DAY_MS)];
    let old = item("hn", 3, NOW - 8 * DAY_MS);
    store.ingest("hn", &recent, None, None, NOW).unwrap();
    store.ingest("cisa", &[old], None, None, NOW).unwrap();

    assert_eq!(store.unread_count(NOW).unwrap(), 2);
    store.mark_seen(NOW).unwrap();
    assert_eq!(store.unread_count(NOW).unwrap(), 0);
}

#[test]
fn list_items_orders_by_published_then_weight() {
    let mut store = Store::open_in_memory().unwrap();
    let mut heavy = item("hn", 1, NOW);
    heavy.weight = 1.25;
    let light = item("hn", 2, NOW);
    let newest = item("hn", 3, NOW + 1_000);
    store
        .ingest(
            "hn",
            &[heavy.clone(), light.clone(), newest.clone()],
            None,
            None,
            NOW,
        )
        .unwrap();

    let rows = store.list_items(10, NOW).unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        vec![newest.id.as_str(), heavy.id.as_str(), light.id.as_str()]
    );
    assert_eq!(rows[0].age_sec, 0);
    assert_eq!(rows[1].age_sec, 0);
}

#[test]
fn prune_drops_old_items_and_keeps_the_newest_hundred_per_source() {
    let mut store = Store::open_in_memory().unwrap();
    let mut items = Vec::new();
    for n in 0..120 {
        items.push(item("hn", n, NOW - 60_000 + n as i64));
    }
    items.push(item("hn", 999, NOW - 40 * DAY_MS));
    items.push(item("cisa", 1, NOW - 1_000));
    store.ingest("hn", &items, None, None, NOW).unwrap();
    store
        .ingest("cisa", &[item("cisa", 1, NOW - 1_000)], None, None, NOW)
        .unwrap();

    store.prune(NOW).unwrap();

    let hn: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE source = 'hn'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hn, 100);
    let oldest_kept: i64 = store
        .conn
        .query_row(
            "SELECT MIN(published_at_ms) FROM items WHERE source = 'hn'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(oldest_kept, NOW - 60_000 + 20);
    let cisa: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE source = 'cisa'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cisa, 1);
}

#[test]
fn due_sources_honours_each_poll_interval() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(
        store
            .due_sources(&[spec("fast", 900), spec("slow", 3600)], NOW)
            .unwrap()
            .len(),
        2
    );

    store
        .ingest("fast", &[item("fast", 1, NOW)], None, None, NOW)
        .unwrap();
    store
        .ingest("slow", &[item("slow", 1, NOW)], None, None, NOW)
        .unwrap();

    let due = store
        .due_sources(&[spec("fast", 900), spec("slow", 3600)], NOW + 901_000)
        .unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, "fast");
    let due = store
        .due_sources(&[spec("fast", 900), spec("slow", 3600)], NOW + 3_601_000)
        .unwrap();
    assert_eq!(due.len(), 2);
}

#[test]
fn all_sources_includes_sources_that_are_not_due() {
    let mut store = Store::open_in_memory().unwrap();
    store.ingest("fast", &[], None, None, NOW).unwrap();
    let specs = [spec("fast", 900)];
    assert!(store.due_sources(&specs, NOW + 1_000).unwrap().is_empty());
    assert_eq!(store.all_sources(&specs).unwrap().len(), 1);
}

#[test]
fn source_error_keeps_the_cache_and_items() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .ingest(
            "hn",
            &[item("hn", 1, NOW)],
            Some("\"etag\""),
            Some("yesterday"),
            NOW,
        )
        .unwrap();
    store
        .record_source_error("hn", "timed out", NOW + 900_000)
        .unwrap();

    let cache = &store
        .due_sources(&[spec("hn", 900)], NOW + 900_000)
        .unwrap();
    assert!(cache.is_empty());
    let (etag, error): (Option<String>, Option<String>) = store
        .conn
        .query_row(
            "SELECT etag, last_error FROM sources WHERE id = 'hn'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(etag.as_deref(), Some("\"etag\""));
    assert_eq!(error.as_deref(), Some("timed out"));
    assert_eq!(store.list_items(10, NOW).unwrap().len(), 1);
}

fn draft(prompt: &str, answer: &str) -> RecallDraft {
    RecallDraft {
        prompt: prompt.to_string(),
        answer: answer.to_string(),
        source: String::new(),
        track: String::new(),
        concept: String::new(),
    }
}

#[test]
fn a_feed_pill_is_created_once_and_comes_due_tomorrow() {
    let mut store = Store::open_in_memory().unwrap();
    let entry = item("hn", 1, NOW);
    store
        .ingest("hn", std::slice::from_ref(&entry), None, None, NOW)
        .unwrap();

    assert!(store.create_feed_pill(&entry.id, NOW).unwrap());
    assert!(!store.create_feed_pill(&entry.id, NOW).unwrap());

    // Not new material: the allowance is untouched and nothing is due today.
    assert_eq!(store.due_count(3, NOW).unwrap(), 0);
    assert!(store.next_card(3, NOW).unwrap().is_none());

    assert_eq!(store.due_count(3, NOW + DAY_MS).unwrap(), 1);
    let card = store.next_card(3, NOW + DAY_MS).unwrap().unwrap();
    assert_eq!(card.id, format!("feed:{}", entry.id));
    assert_eq!(card.question.kind, "recall");
    assert_eq!(card.concept, entry.title);
}

#[test]
fn a_feed_pill_needs_a_summary() {
    let mut store = Store::open_in_memory().unwrap();
    let mut entry = item("hn", 1, NOW);
    entry.summary.clear();
    store
        .ingest("hn", std::slice::from_ref(&entry), None, None, NOW)
        .unwrap();
    assert!(!store.create_feed_pill(&entry.id, NOW).unwrap());
}

#[test]
fn import_is_idempotent_and_enters_the_new_queue() {
    let mut store = Store::open_in_memory().unwrap();
    let cards = [draft("What is a move?", "A transfer of ownership.")];

    let first = store.import_recall("rust", &cards, NOW).unwrap();
    assert_eq!(
        first,
        ImportStats {
            imported: 1,
            skipped: 0
        }
    );
    let again = store.import_recall("rust", &cards, NOW).unwrap();
    assert_eq!(
        again,
        ImportStats {
            imported: 0,
            skipped: 1
        }
    );

    assert_eq!(store.due_count(3, NOW).unwrap(), 1);
    let card = store.next_card(3, NOW).unwrap().unwrap();
    assert_eq!(card.question.kind, "recall");
    assert_eq!(card.track, "rust");
    assert_eq!(card.question.prompt, "What is a move?");
}

#[test]
fn import_skips_empty_cards() {
    let mut store = Store::open_in_memory().unwrap();
    let stats = store
        .import_recall("deck", &[draft("  ", "answer")], NOW)
        .unwrap();
    assert_eq!(stats.imported, 0);
    assert_eq!(stats.skipped, 1);
}

#[test]
fn reloading_the_corpus_keeps_runtime_cards() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    store
        .import_recall("deck", &[draft("Q", "A")], NOW)
        .unwrap();
    let entry = item("hn", 1, NOW);
    store
        .ingest("hn", std::slice::from_ref(&entry), None, None, NOW)
        .unwrap();
    store.create_feed_pill(&entry.id, NOW).unwrap();

    let stats = store.load_corpus(dir.path()).unwrap();
    assert_eq!(stats.removed, 0);

    let active: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM cards WHERE origin <> 'authored' AND active = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active, 2);
}

fn generated(prompt: &str) -> Lesson {
    Lesson {
        id: format!("gen:{}", prompt.to_lowercase().replace(' ', "-")),
        track: "rust".to_string(),
        concept: "Concept".to_string(),
        source: String::new(),
        body: "A generated body long enough to look like a real card.".to_string(),
        snippet: Snippet {
            lang: String::new(),
            code: String::new(),
        },
        question: Question {
            kind: "choice".to_string(),
            prompt: prompt.to_string(),
            options: vec!["a".into(), "b".into(), "c".into(), "d".into()],
            answer: 1,
            explain: "Because b is the only correct option.".to_string(),
        },
    }
}

#[test]
fn generated_cards_wait_for_approval() {
    let mut store = Store::open_in_memory().unwrap();
    let card = generated("What is a move?");

    assert_eq!(
        store
            .insert_generated(std::slice::from_ref(&card), NOW)
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .insert_generated(std::slice::from_ref(&card), NOW)
            .unwrap(),
        0
    );
    assert_eq!(store.pending_count().unwrap(), 1);
    assert_eq!(store.due_count(3, NOW).unwrap(), 0);
    assert!(store.next_card(3, NOW).unwrap().is_none());
    assert_eq!(store.inbox_cards(10).unwrap().len(), 1);

    assert!(store.approve(&card.id).unwrap());
    assert!(!store.approve(&card.id).unwrap());
    assert_eq!(store.pending_count().unwrap(), 0);
    assert_eq!(store.due_count(3, NOW).unwrap(), 1);
    assert_eq!(store.next_card(3, NOW).unwrap().unwrap().id, card.id);
}

#[test]
fn discarded_generated_cards_do_not_return() {
    let mut store = Store::open_in_memory().unwrap();
    let card = generated("What is a borrow?");
    store
        .insert_generated(std::slice::from_ref(&card), NOW)
        .unwrap();

    assert!(store.discard(&card.id).unwrap());
    assert_eq!(store.pending_count().unwrap(), 0);
    assert_eq!(
        store
            .insert_generated(std::slice::from_ref(&card), NOW)
            .unwrap(),
        0
    );
    assert!(store.next_card(3, NOW).unwrap().is_none());
}

#[test]
fn known_cards_include_pending_and_discarded_ones() {
    let mut store = Store::open_in_memory().unwrap();
    let kept = generated("What is a move?");
    let dropped = generated("What is a borrow?");
    store
        .insert_generated(&[kept.clone(), dropped.clone()], NOW)
        .unwrap();
    assert!(store.discard(&dropped.id).unwrap());

    let known = store.known_cards(10).unwrap();
    let prompts: Vec<&str> = known.iter().map(|card| card.prompt.as_str()).collect();
    assert!(prompts.contains(&"What is a move?"));
    assert!(prompts.contains(&"What is a borrow?"));
    assert!(known.iter().all(|card| card.origin == "generated"));
}

#[test]
fn the_daily_generation_cap_resets_with_the_day() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(store.generated_today(NOW).unwrap(), 0);
    store.record_generated(4, NOW).unwrap();
    assert_eq!(store.generated_today(NOW).unwrap(), 4);
    assert_eq!(store.generated_today(NOW + DAY_MS).unwrap(), 0);
}

#[test]
fn lesson_queue_lists_new_cards_in_reader_order() {
    let dir = two_track_corpus();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();

    let queue = store.lesson_queue(3, NOW, 10).unwrap();
    assert_eq!(queue.cards.len(), 2);
    assert_eq!(queue.cards[0].id, "rust.alpha-lesson");
    assert_eq!(queue.cards[1].id, "swe.gamma-lesson");
    assert_eq!(queue.due, 2);
    assert_eq!(queue.new_remaining, 2);

    store
        .grade("rust.alpha-lesson", Grade::Good, 0, NOW)
        .unwrap();
    let after = store.lesson_queue(3, NOW, 10).unwrap();
    assert_eq!(after.cards.len(), 1);
    assert_eq!(after.cards[0].id, "swe.gamma-lesson");
    assert_eq!(after.new_remaining, 1);
}

#[test]
fn lesson_queue_honors_the_new_allowance() {
    let dir = two_track_corpus();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();

    let queue = store.lesson_queue(1, NOW, 10).unwrap();
    assert_eq!(queue.cards.len(), 1);
    assert_eq!(queue.new_remaining, 1);
    assert_eq!(queue.due, 1);
}

#[test]
fn lesson_queue_lists_due_reviews_before_new_cards() {
    let dir = two_track_corpus();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    store
        .grade("rust.alpha-lesson", Grade::Good, 0, NOW)
        .unwrap();

    let queue = store.lesson_queue(3, NOW + DAY_MS + 1, 10).unwrap();
    assert_eq!(queue.cards.len(), 2);
    assert_eq!(queue.cards[0].id, "rust.alpha-lesson");
    assert_eq!(queue.cards[1].id, "swe.gamma-lesson");
    assert_eq!(queue.due, 2);
}

#[test]
fn lesson_queue_skips_pending_generated_cards() {
    let dir = corpus_dir();
    let mut store = Store::open_in_memory().unwrap();
    store.load_corpus(dir.path()).unwrap();
    let card = generated("What is a queue?");
    store
        .insert_generated(std::slice::from_ref(&card), NOW)
        .unwrap();

    let queue = store.lesson_queue(3, NOW, 10).unwrap();
    assert!(queue.cards.iter().all(|queued| queued.id != card.id));
    assert_eq!(queue.cards.len(), 1);
}

#[test]
fn generation_jobs_survive_a_runner_restart() {
    let mut store = Store::open_in_memory().unwrap();
    let topics = vec!["rust".to_string()];

    let first = store.enqueue_generation(&topics, 2, NOW).unwrap();
    let second = store.enqueue_generation(&topics, 1, NOW + 1).unwrap();
    assert_eq!((first, second), (1, 2));
    assert_eq!(store.generation_counts().unwrap(), (2, 0));

    let job = store.claim_generation(NOW).unwrap().expect("claimed job");
    assert_eq!(job.id, first);
    assert_eq!(job.topics, topics);
    assert_eq!(job.count, 2);
    assert_eq!(store.generation_counts().unwrap(), (1, 1));

    assert_eq!(store.requeue_running_generations().unwrap(), 1);
    assert_eq!(store.generation_counts().unwrap(), (2, 0));
    let again = store.claim_generation(NOW).unwrap().expect("reclaimed job");
    assert_eq!(again.id, first);
}

#[test]
fn cancelling_queued_jobs_leaves_the_running_one_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let topics = vec!["rust".to_string()];

    store.enqueue_generation(&topics, 1, NOW).unwrap();
    store.enqueue_generation(&topics, 1, NOW).unwrap();
    let running = store.claim_generation(NOW).unwrap().expect("claimed job");

    assert_eq!(store.cancel_queued_generations(None, NOW).unwrap(), 1);
    assert_eq!(store.generation_counts().unwrap(), (0, 1));

    store.finish_generation(running.id, 1, None, NOW).unwrap();
    assert_eq!(store.generation_counts().unwrap(), (0, 0));
    let status = store.generation_status(NOW).unwrap();
    assert_eq!(status.generated_today, 0);
}
