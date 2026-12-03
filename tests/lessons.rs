//! M2 lesson flow over the real `--stdio` dispatcher with a fixture corpus.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Daemon {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    _dir: tempfile::TempDir,
}

impl Daemon {
    fn spawn() -> Self {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let db = dir.path().join("state.db");
        let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/corpus");
        let mut child = Command::new(env!("CARGO_BIN_EXE_devdigest-core"))
            .arg("--stdio")
            .arg("--db")
            .arg(&db)
            .arg("--corpus")
            .arg(corpus)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn devdigest-core --stdio");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
            _dir: dir,
        }
    }

    fn send(&mut self, id: u32, method: &str, params: Value) -> Value {
        let request = json!({"v": 1, "id": id, "method": method, "params": params});
        self.stdin
            .write_all(format!("{request}\n").as_bytes())
            .expect("write request");
        self.stdin.flush().expect("flush request");
        let mut response = String::new();
        let read = self.stdout.read_line(&mut response).expect("read response");
        assert!(read > 0, "daemon closed stdout instead of answering");
        serde_json::from_str(&response).expect("response is a JSON object")
    }

    fn next_card(&mut self, id: u32) -> Value {
        let response = self.send(id, "lesson.next", json!({}));
        assert_eq!(response["ok"], true, "lesson.next failed: {response}");
        response["result"]["card"].clone()
    }

    fn grade(&mut self, id: u32, card_id: &str, grade: u32) -> Value {
        self.send(
            id,
            "lesson.grade",
            json!({"card_id": card_id, "grade": grade, "elapsed_ms": 4_000}),
        )
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn state_get_reports_two_new_cards() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(1, "state.get", json!({}));
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["due"], 2);
    assert_eq!(response["result"]["unread"], 0);
}

#[test]
fn lesson_next_hides_answer_and_explain() {
    let mut daemon = Daemon::spawn();
    let card = daemon.next_card(2);
    assert_eq!(card["id"], "rust.alpha-lesson");
    assert_eq!(card["track"], "rust");
    assert!(card["question"].get("answer").is_none());
    assert!(card["question"].get("explain").is_none());
    assert_eq!(card["question"]["type"], "choice");
    assert_eq!(
        card["question"]["options"]
            .as_array()
            .expect("options")
            .len(),
        4
    );
}

#[test]
fn grading_returns_the_answer_and_explanation() {
    let mut daemon = Daemon::spawn();
    let card = daemon.next_card(3);
    let response = daemon.grade(4, card["id"].as_str().expect("card id"), 3);
    assert_eq!(response["ok"], true, "grade failed: {response}");
    assert_eq!(response["result"]["answer"], 1);
    let explain = response["result"]["explain"].as_str().expect("explain");
    assert!(explain.contains("moves ownership"), "{explain}");
    assert_eq!(response["result"]["interval_days"], 1);
    assert_eq!(response["result"]["ease"], 2.5);
}

#[test]
fn after_grading_the_other_new_card_is_next() {
    let mut daemon = Daemon::spawn();
    let first = daemon.next_card(5);
    let graded = daemon.grade(6, first["id"].as_str().expect("card id"), 3);
    assert_eq!(graded["ok"], true);

    let second = daemon.next_card(7);
    assert_eq!(second["id"], "rust.beta-lesson");
}

#[test]
fn one_new_card_per_day_then_no_lessons() {
    let mut daemon = Daemon::spawn();
    let first = daemon.next_card(8);
    let graded = daemon.grade(9, first["id"].as_str().expect("card id"), 3);
    assert_eq!(graded["ok"], true);

    let response = daemon.send(10, "lesson.next", json!({"new_per_day": 1}));
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "no_lessons");
}

#[test]
fn corpus_reload_reports_two_lessons() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(11, "corpus.reload", json!({}));
    assert_eq!(response["ok"], true, "reload failed: {response}");
    assert_eq!(response["result"]["loaded"], 2);
    assert_eq!(response["result"]["added"], 0);
    assert_eq!(response["result"]["removed"], 0);
}

#[test]
fn reveal_returns_the_answer_without_recording_a_review() {
    let mut daemon = Daemon::spawn();
    let card = daemon.next_card(13);
    let id = card["id"].as_str().expect("card id");

    let before = daemon.send(14, "state.get", json!({}));
    let reveal = daemon.send(15, "lesson.reveal", json!({"card_id": id}));
    assert_eq!(reveal["ok"], true, "reveal failed: {reveal}");
    assert_eq!(reveal["result"]["answer"], 1);
    assert!(
        reveal["result"]["explain"]
            .as_str()
            .expect("explain")
            .contains("moves ownership")
    );

    let after = daemon.send(16, "state.get", json!({}));
    assert_eq!(before["result"]["due"], after["result"]["due"]);
}

#[test]
fn unknown_card_is_reported() {
    let mut daemon = Daemon::spawn();
    let response = daemon.grade(12, "rust.does-not-exist", 3);
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "unknown_card");
}
