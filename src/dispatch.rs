//! The one dispatcher, shared by the UDS server and `--stdio` mode.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::generate;
use crate::protocol::{self, Response};
use crate::scheduler::Grade;
use crate::state::{AppState, now_ms};
use crate::store::StoreError;

const DEFAULT_NEW_PER_DAY: i64 = 3;
const MAX_NEW_PER_DAY: i64 = 50;

#[derive(Debug, Default, Deserialize)]
struct NewPerDayParams {
    #[serde(default)]
    new_per_day: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct LessonQueueParams {
    #[serde(default)]
    new_per_day: Option<i64>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct CancelParams {
    #[serde(default)]
    job_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct GradeParams {
    card_id: String,
    grade: i64,
    #[serde(default)]
    elapsed_ms: i64,
}

#[derive(Debug, Deserialize)]
struct CardIdParams {
    card_id: String,
}

#[derive(Debug, Deserialize)]
struct ItemIdParams {
    item_id: String,
}

#[derive(Debug, Default, Deserialize)]
struct GenerateParams {
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    count: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct InboxParams {
    #[serde(default)]
    limit: Option<i64>,
}

const DEFAULT_INBOX_LIMIT: i64 = 20;
const MAX_INBOX_LIMIT: i64 = 50;

#[derive(Debug, Default, Deserialize)]
struct FeedListParams {
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    mark_seen: Option<bool>,
}

const DEFAULT_FEED_LIMIT: i64 = 30;
const MAX_FEED_LIMIT: i64 = 100;

/// Never panics, never blocks.
pub fn handle_line(state: &AppState, line: &str) -> Response {
    let request = match protocol::parse_line(line) {
        Ok(request) => request,
        Err(response) => return response,
    };
    if request.v != Some(protocol::PROTOCOL_VERSION) {
        return Response::err(
            request.id,
            protocol::UNSUPPORTED_VERSION,
            format!(
                "protocol version must be {} (got {})",
                protocol::PROTOCOL_VERSION,
                request
                    .v
                    .map_or_else(|| "none".to_string(), |v| v.to_string())
            ),
        );
    }
    match request.method.as_str() {
        "hello" => Response::ok(request.id, hello(state)),
        "ping" => Response::ok(request.id, json!({"pong": true, "now_ms": now_ms()})),
        "state.get" => {
            let params: NewPerDayParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.snapshot(clamp_new_per_day(params.new_per_day), now_ms()) {
                Ok(snapshot) => Response::ok(request.id, json!(snapshot)),
                Err(err) => store_error(request.id, err),
            }
        }
        "lesson.next" => {
            let params: NewPerDayParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            let cap = clamp_new_per_day(params.new_per_day);
            match state.next_lesson(cap, now_ms()) {
                Ok(Some(next)) => Response::ok(
                    request.id,
                    json!({
                        "card": next.card,
                        "due": next.due,
                        "new_remaining": next.new_remaining,
                    }),
                ),
                Ok(None) => Response::err(
                    request.id,
                    protocol::NO_LESSONS,
                    "no lessons are due and the new-card allowance is spent",
                ),
                Err(err) => store_error(request.id, err),
            }
        }
        "lesson.queue" => {
            let params: LessonQueueParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            let cap = clamp_new_per_day(params.new_per_day);
            let limit = params.limit.unwrap_or(50).clamp(1, 200) as u32;
            match state.lesson_queue(cap, now_ms(), limit) {
                Ok(queue) => Response::ok(
                    request.id,
                    json!({
                        "cards": queue.cards,
                        "due": queue.due,
                        "new_remaining": queue.new_remaining,
                    }),
                ),
                Err(err) => store_error(request.id, err),
            }
        }
        "lesson.grade" => {
            let params: GradeParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            let Some(grade) = Grade::from_i64(params.grade) else {
                return Response::err(
                    request.id,
                    protocol::BAD_GRADE,
                    format!("grade must be 1..=4 (got {})", params.grade),
                );
            };
            match state.grade(&params.card_id, grade, params.elapsed_ms.max(0), now_ms()) {
                Ok(result) => Response::ok(request.id, json!(result)),
                Err(err) => store_error(request.id, err),
            }
        }
        "lesson.reveal" => {
            let params: CardIdParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.reveal(&params.card_id) {
                Ok(reveal) => Response::ok(request.id, json!(reveal)),
                Err(err) => store_error(request.id, err),
            }
        }
        "corpus.reload" => match state.reload_corpus() {
            Ok(stats) => Response::ok(request.id, json!(stats)),
            Err(err) => store_error(request.id, err),
        },
        "reminder.claim" => {
            let params: NewPerDayParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.claim_reminder(clamp_new_per_day(params.new_per_day), now_ms()) {
                Ok(Some(reminder)) => Response::ok(
                    request.id,
                    json!({
                        "claimed": true,
                        "due": reminder.due,
                        "unread": reminder.unread,
                    }),
                ),
                Ok(None) => Response::ok(request.id, json!({"claimed": false})),
                Err(err) => store_error(request.id, err),
            }
        }
        "feed.list" => {
            let params: FeedListParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            let limit = params
                .limit
                .unwrap_or(DEFAULT_FEED_LIMIT)
                .clamp(1, MAX_FEED_LIMIT) as u32;
            match state.feed_list(limit, params.mark_seen.unwrap_or(false), now_ms()) {
                Ok((items, unread)) => {
                    Response::ok(request.id, json!({"items": items, "unread": unread}))
                }
                Err(err) => store_error(request.id, err),
            }
        }
        "feed.refresh" => Response::ok(request.id, json!({"accepted": state.request_refresh()})),
        "feed.touch" => {
            let params: ItemIdParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.touch_item(&params.item_id, now_ms()) {
                Ok(created) => Response::ok(request.id, json!({"created": created})),
                Err(err) => store_error(request.id, err),
            }
        }
        "generate.run" => {
            let params: GenerateParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            if !state.generator_ready() {
                return Response::err(
                    request.id,
                    protocol::NOT_CONFIGURED,
                    "no generator key is configured",
                );
            }
            let topics = params.topic.and_then(|topic| {
                let topic = topic.trim().to_lowercase();
                (!topic.is_empty()).then_some(vec![topic])
            });
            let count = params.count.map(|count| count.clamp(1, 30) as u32);
            match state.request_generate(topics, count) {
                Ok(Some(job_id)) => {
                    Response::ok(request.id, json!({"accepted": true, "job_id": job_id}))
                }
                Ok(None) => Response::err(
                    request.id,
                    protocol::NOT_CONFIGURED,
                    "the generation queue is unavailable",
                ),
                Err(err) => store_error(request.id, err),
            }
        }
        "generate.cancel" => {
            let params: CancelParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.cancel_generation(params.job_id) {
                Ok(cancelled) => Response::ok(request.id, json!({"cancelled": cancelled})),
                Err(err) => store_error(request.id, err),
            }
        }
        "inbox.list" => {
            let params: InboxParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            let limit = params
                .limit
                .unwrap_or(DEFAULT_INBOX_LIMIT)
                .clamp(1, MAX_INBOX_LIMIT) as u32;
            match state.inbox(limit, now_ms()) {
                Ok((items, pending, generation, error)) => Response::ok(
                    request.id,
                    json!({
                        "items": items,
                        "pending": pending,
                        "queued": generation.queued,
                        "running": generation.running,
                        "generating": generation.running > 0,
                        "generated_today": generation.generated_today,
                        "error": error,
                    }),
                ),
                Err(err) => store_error(request.id, err),
            }
        }
        "inbox.approve" => {
            let params: CardIdParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.approve(&params.card_id) {
                Ok(approved) => Response::ok(request.id, json!({"approved": approved})),
                Err(err) => store_error(request.id, err),
            }
        }
        "card.dismiss" => {
            let params: CardIdParams = match decode(&request.params) {
                Ok(params) => params,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.dismiss(&params.card_id) {
                Ok(dismissed) => Response::ok(request.id, json!({"dismissed": dismissed})),
                Err(err) => store_error(request.id, err),
            }
        }
        "settings.get" => Response::ok(request.id, json!(state.generator_settings())),
        "settings.set" => {
            let input: generate::SettingsInput = match decode(&request.params) {
                Ok(input) => input,
                Err(message) => {
                    return Response::err(request.id, protocol::INVALID_PARAMS, message);
                }
            };
            match state.save_generator_settings(input) {
                Ok(view) => Response::ok(request.id, json!(view)),
                Err(message) => Response::err(request.id, protocol::INVALID_PARAMS, message),
            }
        }
        method => Response::err(
            request.id,
            protocol::UNKNOWN_METHOD,
            format!("unknown method: {method}"),
        ),
    }
}

fn hello(state: &AppState) -> Value {
    json!({
        "name": protocol::NAME,
        "version": protocol::VERSION,
        "protocol": protocol::PROTOCOL_VERSION,
        "caps": protocol::CAPS,
        "pid": std::process::id(),
        "started_at_ms": state.started_at_ms(),
    })
}

/// A missing/null `params` is an empty object; a wrong shape is `invalid_params`.
fn decode<T: DeserializeOwned>(params: &Value) -> Result<T, String> {
    let value = if params.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        params.clone()
    };
    serde_json::from_value(value).map_err(|err| format!("invalid params: {err}"))
}

fn clamp_new_per_day(value: Option<i64>) -> u32 {
    value
        .unwrap_or(DEFAULT_NEW_PER_DAY)
        .clamp(0, MAX_NEW_PER_DAY) as u32
}

fn store_error(id: Option<i64>, err: StoreError) -> Response {
    match err {
        StoreError::UnknownCard(card) => {
            Response::err(id, protocol::UNKNOWN_CARD, format!("unknown card: {card}"))
        }
        other => Response::err(id, protocol::INTERNAL, format!("store error: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GeneratorSetup;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn state() -> Arc<AppState> {
        Arc::new(AppState::new(
            "0.1.0",
            crate::store::Store::open_in_memory().expect("in-memory store"),
            PathBuf::from("/nonexistent"),
            reqwest::Client::new(),
            None,
            GeneratorSetup::disabled(),
        ))
    }

    fn state_with_path(path: PathBuf) -> Arc<AppState> {
        Arc::new(AppState::new(
            "0.1.0",
            crate::store::Store::open_in_memory().expect("in-memory store"),
            PathBuf::from("/nonexistent"),
            reqwest::Client::new(),
            None,
            GeneratorSetup {
                tx: None,
                config: None,
                path,
            },
        ))
    }

    #[test]
    fn hello_reports_protocol_and_caps() {
        let response = handle_line(&state(), r#"{"v":1,"id":1,"method":"hello"}"#);
        let result = response.result.expect("hello result");
        assert_eq!(response.id, Some(1));
        assert_eq!(result["protocol"], 1);
        assert_eq!(result["name"], "devdigest-core");
        assert_eq!(result["caps"][2], "state.get");
        assert_eq!(result["caps"][4], "lesson.reveal");
        assert_eq!(result["caps"][5], "lesson.grade");
        assert_eq!(result["caps"][7], "feed.list");
        assert_eq!(result["caps"][8], "feed.refresh");
        assert_eq!(result["caps"][9], "feed.touch");
        assert_eq!(result["caps"][10], "reminder.claim");
        assert_eq!(result["caps"][11], "generate.run");
        assert_eq!(result["caps"][12], "inbox.list");
        assert_eq!(result["caps"][13], "inbox.approve");
        assert_eq!(result["caps"][14], "card.dismiss");
        assert_eq!(result["caps"][15], "settings.get");
        assert_eq!(result["caps"][16], "settings.set");
        assert_eq!(result["caps"][17], "lesson.queue");
        assert_eq!(result["caps"][18], "generate.cancel");
    }

    #[test]
    fn missing_version_is_unsupported() {
        let response = handle_line(&state(), r#"{"id":4,"method":"ping"}"#);
        assert!(!response.ok);
        assert_eq!(response.id, Some(4));
        assert_eq!(
            response.error.expect("error body").code,
            protocol::UNSUPPORTED_VERSION
        );
    }

    #[test]
    fn wrong_version_is_unsupported() {
        let response = handle_line(&state(), r#"{"v":2,"id":5,"method":"ping"}"#);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::UNSUPPORTED_VERSION
        );
    }

    #[test]
    fn unknown_method_reports_id() {
        let response = handle_line(&state(), r#"{"v":1,"id":9,"method":"nope"}"#);
        assert!(!response.ok);
        assert_eq!(response.id, Some(9));
        assert_eq!(
            response.error.expect("error body").code,
            protocol::UNKNOWN_METHOD
        );
    }

    #[test]
    fn malformed_line_has_null_id() {
        let response = handle_line(&state(), "garbage");
        assert!(!response.ok);
        assert_eq!(response.id, None);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::BAD_REQUEST
        );
    }

    #[test]
    fn empty_store_reports_no_lessons() {
        let response = handle_line(&state(), r#"{"v":1,"id":3,"method":"lesson.next"}"#);
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::NO_LESSONS
        );
    }

    #[test]
    fn empty_store_has_an_empty_lesson_queue() {
        let response = handle_line(&state(), r#"{"v":1,"id":30,"method":"lesson.queue"}"#);
        let result = response.result.expect("queue result");
        assert_eq!(result["cards"], json!([]));
        assert_eq!(result["due"], 0);
    }

    #[test]
    fn invalid_grade_is_reported() {
        let response = handle_line(
            &state(),
            r#"{"v":1,"id":4,"method":"lesson.grade","params":{"card_id":"rust.x","grade":9}}"#,
        );
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::BAD_GRADE
        );
    }

    #[test]
    fn missing_grade_params_are_invalid() {
        let response = handle_line(
            &state(),
            r#"{"v":1,"id":5,"method":"lesson.grade","params":{}}"#,
        );
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::INVALID_PARAMS
        );
    }

    #[test]
    fn feed_list_is_empty_on_a_fresh_store() {
        let response = handle_line(&state(), r#"{"v":1,"id":6,"method":"feed.list"}"#);
        let result = response.result.expect("feed.list result");
        assert_eq!(result["items"], json!([]));
        assert_eq!(result["unread"], 0);
    }

    #[test]
    fn feed_refresh_is_rejected_without_a_refresher() {
        let response = handle_line(&state(), r#"{"v":1,"id":7,"method":"feed.refresh"}"#);
        assert_eq!(response.result.expect("result")["accepted"], false);
    }

    #[test]
    fn reminder_is_not_claimed_with_nothing_due() {
        let response = handle_line(&state(), r#"{"v":1,"id":8,"method":"reminder.claim"}"#);
        assert_eq!(response.result.expect("result")["claimed"], false);
    }

    #[test]
    fn settings_round_trip_through_the_protocol() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_with_path(dir.path().join("generator.json"));

        let get = handle_line(&state, r#"{"v":1,"id":20,"method":"settings.get"}"#);
        assert_eq!(get.result.expect("view")["provider"], "openai_compatible");

        let response = handle_line(
            &state,
            r#"{"v":1,"id":21,"method":"settings.set","params":{"provider":"opencode","model":"deepseek-v4.1-flash","api_key":"test-key","topics":["rust"],"per_batch":4}}"#,
        );
        let view = response.result.expect("saved view");
        assert_eq!(view["provider"], "opencode");
        assert_eq!(view["has_key"], true);
        assert_eq!(view["per_batch"], 4);

        let again = handle_line(&state, r#"{"v":1,"id":22,"method":"settings.get"}"#);
        assert_eq!(again.result.expect("view")["model"], "deepseek-v4.1-flash");
        assert!(dir.path().join("generator.json").is_file());
    }

    #[test]
    fn settings_reject_an_insecure_base_url() {
        let response = handle_line(
            &state(),
            r#"{"v":1,"id":23,"method":"settings.set","params":{"provider":"openai_compatible","base_url":"http://example.com/v1","model":"m","api_key":"k"}}"#,
        );
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::INVALID_PARAMS
        );
    }

    #[test]
    fn generate_is_rejected_without_a_key() {
        let response = handle_line(&state(), r#"{"v":1,"id":11,"method":"generate.run"}"#);
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::NOT_CONFIGURED
        );
    }

    #[test]
    fn inbox_is_empty_on_a_fresh_store() {
        let response = handle_line(&state(), r#"{"v":1,"id":12,"method":"inbox.list"}"#);
        let result = response.result.expect("inbox result");
        assert_eq!(result["items"], json!([]));
        assert_eq!(result["pending"], 0);
        assert_eq!(result["queued"], 0);
        assert_eq!(result["running"], 0);
        assert_eq!(result["generating"], false);
    }

    #[test]
    fn generation_jobs_queue_and_cancel() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let state = Arc::new(AppState::new(
            "0.1.0",
            crate::store::Store::open_in_memory().expect("in-memory store"),
            PathBuf::from("/nonexistent"),
            reqwest::Client::new(),
            None,
            GeneratorSetup {
                tx: Some(tx),
                config: Some(generate::Config {
                    provider: generate::Provider::OpenAiCompatible,
                    base_url: "https://example.com/v1".to_string(),
                    model: "test".to_string(),
                    api_key: "test-key".to_string(),
                    session: String::new(),
                    topics: vec!["rust".to_string()],
                    per_batch: 4,
                }),
                path: PathBuf::from("/nonexistent/generator.json"),
            },
        ));

        let run = handle_line(&state, r#"{"v":1,"id":40,"method":"generate.run"}"#);
        assert!(run.result.expect("run result")["accepted"] == true);

        let inbox = handle_line(&state, r#"{"v":1,"id":41,"method":"inbox.list"}"#);
        let result = inbox.result.expect("inbox result");
        assert_eq!(result["queued"], 1);
        assert_eq!(result["running"], 0);

        let cancel = handle_line(&state, r#"{"v":1,"id":42,"method":"generate.cancel"}"#);
        assert_eq!(cancel.result.expect("cancel result")["cancelled"], 1);

        let after = handle_line(&state, r#"{"v":1,"id":43,"method":"inbox.list"}"#);
        assert_eq!(after.result.expect("inbox result")["queued"], 0);
    }

    #[test]
    fn approving_an_unknown_card_is_false() {
        let response = handle_line(
            &state(),
            r#"{"v":1,"id":13,"method":"inbox.approve","params":{"card_id":"nope"}}"#,
        );
        assert_eq!(response.result.expect("result")["approved"], false);
    }

    #[test]
    fn dismissing_an_unknown_card_is_false() {
        let response = handle_line(
            &state(),
            r#"{"v":1,"id":14,"method":"card.dismiss","params":{"card_id":"nope"}}"#,
        );
        assert_eq!(response.result.expect("result")["dismissed"], false);
    }

    #[test]
    fn feed_touch_of_an_unknown_item_is_not_an_error() {
        let response = handle_line(
            &state(),
            r#"{"v":1,"id":9,"method":"feed.touch","params":{"item_id":"missing"}}"#,
        );
        assert_eq!(response.result.expect("result")["created"], false);
    }

    #[test]
    fn feed_touch_requires_an_item_id() {
        let response = handle_line(&state(), r#"{"v":1,"id":10,"method":"feed.touch"}"#);
        assert!(!response.ok);
        assert_eq!(
            response.error.expect("error body").code,
            protocol::INVALID_PARAMS
        );
    }
}
