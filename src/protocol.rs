//! NDJSON wire protocol shared by the UDS server and `--stdio` mode.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: u8 = 1;
pub const NAME: &str = "devdigest-core";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CAPS: [&str; 19] = [
    "hello",
    "ping",
    "state.get",
    "lesson.next",
    "lesson.reveal",
    "lesson.grade",
    "corpus.reload",
    "feed.list",
    "feed.refresh",
    "feed.touch",
    "reminder.claim",
    "generate.run",
    "inbox.list",
    "inbox.approve",
    "card.dismiss",
    "settings.get",
    "settings.set",
    "lesson.queue",
    "generate.cancel",
];

pub const BAD_REQUEST: &str = "bad_request";
pub const UNSUPPORTED_VERSION: &str = "unsupported_version";
pub const UNKNOWN_METHOD: &str = "unknown_method";
pub const LINE_TOO_LONG: &str = "line_too_long";
pub const INVALID_PARAMS: &str = "invalid_params";
pub const NO_LESSONS: &str = "no_lessons";
pub const UNKNOWN_CARD: &str = "unknown_card";
pub const BAD_GRADE: &str = "bad_grade";
pub const NOT_CONFIGURED: &str = "not_configured";
pub const INTERNAL: &str = "internal";

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub v: Option<u8>,
    #[serde(default)]
    pub id: Option<i64>,
    pub method: String,
    /// Method-specific params; methods that take none ignore this.
    #[allow(dead_code)]
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct Response {
    pub id: Option<i64>,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

/// Server-initiated message. No v1 method emits one yet.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub event: String,
    pub data: Value,
}

impl Response {
    pub fn ok(id: Option<i64>, result: Value) -> Self {
        Self {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Option<i64>, code: &str, message: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            result: None,
            error: Some(ErrorBody {
                code: code.to_string(),
                message: message.into(),
            }),
        }
    }
}

/// Parse one request line. Syntax errors carry a `bad_request` response with
/// `id: null`, since the id is unknown when the line does not parse.
pub fn parse_line(line: &str) -> Result<Request, Response> {
    serde_json::from_str(line)
        .map_err(|err| Response::err(None, BAD_REQUEST, format!("invalid request: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_valid_request() {
        let req = parse_line(r#"{"v":1,"id":7,"method":"ping","params":{}}"#).unwrap();
        assert_eq!(req.v, Some(1));
        assert_eq!(req.id, Some(7));
        assert_eq!(req.method, "ping");
    }

    #[test]
    fn ignores_unknown_fields_and_params() {
        let req =
            parse_line(r#"{"v":1,"id":1,"method":"ping","params":{"junk":true},"x":2}"#).unwrap();
        assert_eq!(req.params, json!({"junk": true}));
    }

    #[test]
    fn missing_version_parses_with_none() {
        let req = parse_line(r#"{"id":1,"method":"ping"}"#).unwrap();
        assert_eq!(req.v, None);
        assert_eq!(req.id, Some(1));
    }

    #[test]
    fn missing_method_is_bad_request() {
        let resp = parse_line(r#"{"v":1,"id":1}"#).unwrap_err();
        assert!(!resp.ok);
        assert_eq!(resp.id, None);
        assert_eq!(resp.error.unwrap().code, BAD_REQUEST);
    }

    #[test]
    fn malformed_line_is_bad_request() {
        let resp = parse_line("{not json").unwrap_err();
        assert_eq!(resp.id, None);
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, BAD_REQUEST);
    }

    #[test]
    fn ok_response_serializes() {
        let resp = Response::ok(Some(3), json!({"pong": true}));
        let value = serde_json::to_value(&resp).unwrap();
        assert_eq!(
            value,
            json!({"id": 3, "ok": true, "result": {"pong": true}})
        );
    }

    #[test]
    fn err_response_omits_result() {
        let resp = Response::err(None, UNKNOWN_METHOD, "nope");
        let value = serde_json::to_value(&resp).unwrap();
        assert_eq!(
            value,
            json!({"id": null, "ok": false, "error": {"code": "unknown_method", "message": "nope"}})
        );
        assert!(value.get("result").is_none());
    }

    #[test]
    fn event_serializes() {
        let event = Event {
            event: "tick".into(),
            data: json!({"n": 1}),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"event": "tick", "data": {"n": 1}})
        );
    }
}
