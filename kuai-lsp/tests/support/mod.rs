use std::collections::VecDeque;
use std::process::{Command, Stdio};

use lsp_server::{Message, Notification, Request, Response};
use serde_json::{Value, json};

pub const URI: &str = "file:///draft.ku";

pub fn request(id: i32, method: &str, params: Value) -> Message {
    Message::Request(Request::new(id.into(), method.into(), params))
}

pub fn notify(method: &str, params: Value) -> Message {
    Message::Notification(Notification::new(method.into(), params))
}

pub fn open(text: &str) -> Message {
    notify(
        "textDocument/didOpen",
        json!({"textDocument": {
            "uri": URI, "version": 1, "languageId": "kuai", "text": text
        }}),
    )
}

pub fn change(version: i32, text: &str) -> Message {
    notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": URI, "version": version},
            "contentChanges": [{"text": text}]
        }),
    )
}

pub fn close() -> Message {
    notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": URI}}),
    )
}

pub struct Session {
    pub capabilities: Value,
    pub diagnostics: Vec<Value>,
    replies: VecDeque<Response>,
}

impl Session {
    pub fn response(&mut self, id: i32) -> Response {
        let reply = self.replies.pop_front().expect("missing response");
        assert_eq!(reply.id, id.into());
        reply
    }
}

// Exercise the real transport. Diagnostics can arrive between any two replies.
pub fn run(client: Value, messages: impl IntoIterator<Item = Message>) -> Session {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kuai-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = [
        request(
            0,
            "initialize",
            json!({"capabilities": {"textDocument":client}}),
        ),
        notify("initialized", json!({})),
    ];
    let stop = [
        request(-1, "shutdown", json!(null)),
        notify("exit", json!(null)),
    ];
    for message in start.into_iter().chain(messages).chain(stop) {
        message.write(child.stdin.as_mut().unwrap()).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let mut stdout = output.stdout.as_slice();
    let mut diagnostics = Vec::new();
    let mut replies = VecDeque::new();
    while let Some(message) = Message::read(&mut stdout).unwrap() {
        match message {
            Message::Response(reply) => replies.push_back(reply),
            Message::Notification(n) => {
                assert_eq!(n.method, "textDocument/publishDiagnostics");
                diagnostics.push(n.params);
            }
            Message::Request(r) => panic!("unexpected server request {r:?}"),
        }
    }
    let init = replies.pop_front().unwrap();
    assert_eq!(init.id, 0.into());
    let capabilities = init.response_result.unwrap()["capabilities"].take();
    let shutdown = replies.pop_back().unwrap();
    assert_eq!(shutdown.id, (-1).into());
    assert!(shutdown.response_result.is_ok());
    Session {
        capabilities,
        diagnostics,
        replies,
    }
}
