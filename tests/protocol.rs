//! Integration tests over the real `--stdio` dispatcher path.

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

    fn send(&mut self, line: &str) -> Value {
        self.stdin
            .write_all(format!("{line}\n").as_bytes())
            .expect("write request");
        self.stdin.flush().expect("flush request");
        let mut response = String::new();
        let read = self.stdout.read_line(&mut response).expect("read response");
        assert!(read > 0, "daemon closed stdout instead of answering");
        assert!(response.ends_with('\n'), "response must end with a newline");
        serde_json::from_str(&response).expect("response is a JSON object")
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn request(id: u32, method: &str) -> String {
    json!({"v": 1, "id": id, "method": method}).to_string()
}

#[test]
fn hello_returns_protocol_one() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(&request(1, "hello"));
    assert_eq!(response["id"], 1);
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["protocol"], 1);
    assert_eq!(response["result"]["name"], "devdigest-core");
    assert_eq!(response["result"]["version"], "0.1.0");
    assert!(response["result"]["pid"].as_u64().is_some());
    assert!(response["result"]["started_at_ms"].as_i64().is_some());
}

#[test]
fn ping_returns_pong_true() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(&request(2, "ping"));
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["pong"], true);
    assert!(response["result"]["now_ms"].as_i64().is_some());
}

#[test]
fn state_get_returns_empty_counters() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(&request(3, "state.get"));
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["due"], 0);
    assert_eq!(response["result"]["unread"], 0);
    assert_eq!(response["result"]["stale_sec"], 0);
    assert_eq!(response["result"]["core_version"], "0.1.0");
    assert!(response["result"]["uptime_sec"].as_i64().is_some());
}

#[test]
fn unknown_method_is_an_error() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send(&request(4, "does.not.exist"));
    assert_eq!(response["id"], 4);
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "unknown_method");
    assert!(response.get("result").is_none());
}

#[test]
fn malformed_json_keeps_the_connection_open() {
    let mut daemon = Daemon::spawn();
    let response = daemon.send("{not json");
    assert_eq!(response["id"], Value::Null);
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "bad_request");

    let after = daemon.send(&request(5, "ping"));
    assert_eq!(after["id"], 5);
    assert_eq!(after["ok"], true);
    assert_eq!(after["result"]["pong"], true);
}
