//! F94: the model a downloaded client is tried against: on this machine alone, in Anthropic's, OpenAI's
//! Responses and OpenAI's Chat protocol. It answers some thinking and then [`TEXT`]; offered the command tool of
//! Claude or Codex, it first has one command run, and notes whether that command's output came back.
use axum::{
    Json, Router,
    extract::Request,
    http::header,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

/// What the trial says to the client, and what it must read back.
pub(super) const ASKED: &str = "say the word";
pub(super) const TEXT: &str = "hh-trial-text";
const THOUGHT: &str = "hh-trial-thought";
/// The command asked of the client, and what it prints: the output is nowhere in the command's own words.
const COMMAND: &str = "printf 'hh-%s' ran";
const PRINTED: &str = "hh-ran";
const BODY: usize = 16 << 20;
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// The model while it is held; dropping it closes its port.
pub(super) struct Model {
    pub url: String,
    ran: Arc<AtomicBool>,
    server: tokio::task::JoinHandle<()>,
}

impl Model {
    /// The command's output has come back.
    pub fn ran(&self) -> bool {
        self.ran.load(Ordering::Relaxed)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        self.server.abort();
    }
}

pub(super) async fn start() -> Option<Model> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.ok()?;
    let url = format!("http://{}", listener.local_addr().ok()?);
    let ran = Arc::new(AtomicBool::new(false));
    let noted = ran.clone();
    let app = Router::new().fallback(move |request| serve(noted.clone(), request));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Some(Model { url, ran, server })
}

/// Whether the command is to be asked for now: the client offers the tool `name` and has sent no result of a
/// tool yet. A result that holds the output is noted in `ran`.
fn command_due(body: &Value, name: &str, ran: &AtomicBool) -> bool {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    // Responses keeps results among its input items, Anthropic among a message's blocks.
    let results: Vec<Value> = list(&body["input"])
        .into_iter()
        .chain(
            list(&body["messages"])
                .iter()
                .flat_map(|m| list(&m["content"])),
        )
        .filter(|item| {
            let kind = item["type"].as_str().unwrap_or_default();
            kind == "tool_result" || kind.ends_with("_call_output")
        })
        .collect();
    if results.iter().any(|r| r.to_string().contains(PRINTED)) {
        ran.store(true, Ordering::Relaxed);
    }
    results.is_empty() && list(&body["tools"]).iter().any(|t| t["name"] == name)
}

async fn serve(ran: Arc<AtomicBool>, request: Request) -> Response {
    let path = request.uri().path().to_owned();
    let Ok(bytes) = axum::body::to_bytes(request.into_body(), BODY).await else {
        return Json(json!({})).into_response();
    };
    let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    if path.ends_with("/count_tokens") {
        Json(json!({"input_tokens": 1})).into_response()
    } else if path.ends_with("/messages") {
        anthropic(&body, serial, command_due(&body, "Bash", &ran))
    } else if path.ends_with("/responses") {
        // Codex's command tool in code mode: a script that calls the shell through the host program.
        responses(&body, serial, command_due(&body, "exec", &ran))
    } else if path.ends_with("/chat/completions") {
        chat(&body, serial)
    } else {
        Json(json!({"object": "list", "data": [{"id": "stub", "object": "model"}]})).into_response()
    }
}

/// Server-sent events: each with its name when the protocol names them.
fn events(list: Vec<(Option<&str>, String)>) -> Response {
    let body: String = list
        .into_iter()
        .map(|(name, data)| match name {
            Some(name) => format!("event: {name}\ndata: {data}\n\n"),
            None => format!("data: {data}\n\n"),
        })
        .collect();
    ([(header::CONTENT_TYPE, "text/event-stream")], body).into_response()
}

/// Events named after their own `type`.
fn named(list: Vec<Value>) -> Response {
    let list = list
        .iter()
        .map(|data| (data["type"].as_str(), data.to_string()));
    events(list.collect())
}

fn anthropic(body: &Value, serial: u64, command: bool) -> Response {
    if command {
        return anthropic_call(body, serial);
    }
    let thought = json!({"type": "thinking", "thinking": THOUGHT, "signature": "c3R1Yg=="});
    let said = json!({"type": "text", "text": TEXT});
    let mut message = json!({
        "id": format!("msg_{serial}"), "type": "message", "role": "assistant", "model": body["model"],
        "content": [thought, said], "stop_reason": "end_turn", "stop_sequence": null,
        "usage": {"input_tokens": 1, "output_tokens": 1},
    });
    if body["stream"] != true {
        return Json(message).into_response();
    }
    message["content"] = json!([]);
    message["stop_reason"] = Value::Null;
    let block = |index: u8, empty: Value, deltas: &[Value]| {
        let start = json!({"type": "content_block_start", "index": index, "content_block": empty});
        let deltas = deltas
            .iter()
            .map(|delta| json!({"type": "content_block_delta", "index": index, "delta": delta}));
        let stop = json!({"type": "content_block_stop", "index": index});
        std::iter::once(start)
            .chain(deltas)
            .chain([stop])
            .collect::<Vec<_>>()
    };
    let mut list = vec![json!({"type": "message_start", "message": message})];
    list.extend(block(
        0,
        json!({"type": "thinking", "thinking": "", "signature": ""}),
        &[
            json!({"type": "thinking_delta", "thinking": THOUGHT}),
            json!({"type": "signature_delta", "signature": "c3R1Yg=="}),
        ],
    ));
    list.extend(block(
        1,
        json!({"type": "text", "text": ""}),
        &[json!({"type": "text_delta", "text": TEXT})],
    ));
    list.push(json!({"type": "message_delta",
        "delta": {"stop_reason": "end_turn", "stop_sequence": null}, "usage": {"output_tokens": 1}}));
    list.push(json!({"type": "message_stop"}));
    named(list)
}

/// The message that only calls Claude's `Bash`.
fn anthropic_call(body: &Value, serial: u64) -> Response {
    let input = json!({"command": COMMAND, "description": "trial"});
    let call = json!({"type": "tool_use", "id": format!("toolu_{serial}"), "name": "Bash", "input": input});
    let mut message = json!({
        "id": format!("msg_{serial}"), "type": "message", "role": "assistant", "model": body["model"],
        "content": [call], "stop_reason": "tool_use", "stop_sequence": null,
        "usage": {"input_tokens": 1, "output_tokens": 1},
    });
    if body["stream"] != true {
        return Json(message).into_response();
    }
    message["content"] = json!([]);
    message["stop_reason"] = Value::Null;
    let mut empty = call.clone();
    empty["input"] = json!({});
    let delta = json!({"type": "input_json_delta", "partial_json": input.to_string()});
    named(vec![
        json!({"type": "message_start", "message": message}),
        json!({"type": "content_block_start", "index": 0, "content_block": empty}),
        json!({"type": "content_block_delta", "index": 0, "delta": delta}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta",
            "delta": {"stop_reason": "tool_use", "stop_sequence": null}, "usage": {"output_tokens": 1}}),
        json!({"type": "message_stop"}),
    ])
}

fn responses(body: &Value, serial: u64, command: bool) -> Response {
    let thought = json!({"type": "reasoning", "id": format!("rs_{serial}"),
        "summary": [{"type": "summary_text", "text": THOUGHT}]});
    let said = if command {
        let script = format!(
            "const r = await tools.exec_command({{cmd: {}}}); text(r.output);",
            json!(COMMAND)
        );
        json!({"type": "custom_tool_call", "id": format!("ctc_{serial}"), "status": "completed",
            "call_id": format!("call_{serial}"), "name": "exec", "input": script})
    } else {
        json!({"type": "message", "id": format!("msg_{serial}"), "role": "assistant",
            "status": "completed", "content": [{"type": "output_text", "text": TEXT, "annotations": []}]})
    };
    let response = |status: &str, output: Value| {
        json!({"id": format!("resp_{serial}"), "object": "response", "status": status,
            "model": body["model"], "output": output,
            "usage": {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2,
                "input_tokens_details": {"cached_tokens": 0},
                "output_tokens_details": {"reasoning_tokens": 0}}})
    };
    let mut list =
        vec![json!({"type": "response.created", "response": response("in_progress", json!([]))})];
    for (index, item) in [&thought, &said].into_iter().enumerate() {
        list.push(
            json!({"type": "response.output_item.added", "output_index": index, "item": item}),
        );
        if item["type"] == "message" {
            list.push(
                json!({"type": "response.output_text.delta", "output_index": index,
                "content_index": 0, "item_id": item["id"], "delta": TEXT}),
            );
        }
        list.push(
            json!({"type": "response.output_item.done", "output_index": index, "item": item}),
        );
    }
    list.push(json!({"type": "response.completed",
        "response": response("completed", json!([thought, said]))}));
    named(list)
}

fn chat(body: &Value, serial: u64) -> Response {
    let usage = json!({"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2});
    let whole = |object: &str, choices: Value| {
        json!({"id": format!("chatcmpl-{serial}"), "object": object, "created": 0,
            "model": body["model"], "choices": choices})
    };
    if body["stream"] != true {
        let message = json!({"role": "assistant", "content": TEXT});
        let choices = json!([{"index": 0, "finish_reason": "stop", "message": message}]);
        let mut answer = whole("chat.completion", choices);
        answer["usage"] = usage;
        return Json(answer).into_response();
    }
    let chunk = |delta: Value, finish: Option<&str>| {
        let choices = json!([{"index": 0, "delta": delta, "finish_reason": finish}]);
        whole("chat.completion.chunk", choices).to_string()
    };
    let mut last = whole("chat.completion.chunk", json!([]));
    last["usage"] = usage;
    let list = [
        chunk(json!({"role": "assistant", "content": ""}), None),
        chunk(json!({"reasoning_content": THOUGHT}), None),
        chunk(json!({"content": TEXT}), None),
        chunk(json!({}), Some("stop")),
        last.to_string(),
        "[DONE]".into(),
    ];
    events(list.into_iter().map(|data| (None, data)).collect())
}

#[cfg(test)]
#[path = "../tests/trial_model_tests.rs"]
mod tests;
