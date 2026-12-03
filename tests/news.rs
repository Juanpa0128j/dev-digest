//! M4 news flow over `--stdio`: offline, no refresher, no network.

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
        let corpus = dir.path().join("empty");
        std::fs::create_dir(&corpus).expect("empty corpus dir");
        let db = dir.path().join("state.db");
        let mut child = Command::new(env!("CARGO_BIN_EXE_devdigest-core"))
            .arg("--stdio")
            .arg("--db")
            .arg(&db)
            .arg("--corpus")
            .arg(&corpus)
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
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn feed_list_is_empty_on_a_fresh_database() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(1, "feed.list", json!({}));
    assert_eq!(response["ok"], true, "feed.list failed: {response}");
    assert_eq!(response["result"]["items"], json!([]));
    assert_eq!(response["result"]["unread"], 0);
}

#[test]
fn feed_list_accepts_limit_and_mark_seen() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(2, "feed.list", json!({"limit": 5, "mark_seen": true}));
    assert_eq!(response["ok"], true, "feed.list failed: {response}");
    assert_eq!(response["result"]["items"], json!([]));
    assert_eq!(response["result"]["unread"], 0);
}

#[test]
fn feed_refresh_is_not_accepted_without_a_refresher() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(3, "feed.refresh", json!({}));
    assert_eq!(response["ok"], true, "feed.refresh failed: {response}");
    assert_eq!(response["result"]["accepted"], false);
}

#[test]
fn state_get_still_reports_due_and_unread() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(4, "state.get", json!({}));
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["due"], 0);
    assert_eq!(response["result"]["unread"], 0);
    assert!(response["result"]["uptime_sec"].as_i64().is_some());
}

#[test]
fn hello_advertises_the_feed_methods() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(5, "hello", json!({}));
    let caps = response["result"]["caps"]
        .as_array()
        .expect("caps array")
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    assert!(caps.contains(&"feed.list"));
    assert!(caps.contains(&"feed.refresh"));
}
