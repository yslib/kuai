use std::process::{Command, Stdio};

use lsp_server::{ErrorCode, Message, Notification, Request, Response};
use serde_json::json;

#[test]
fn format_open_documents_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kuai-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let uri = "file:///draft.ku";
    let source = include_str!("cases/format.ku").trim_end();
    let expected = "func f() {\n  let x = \"中文🐾\";\n}";
    let request = |id: i32, method: &str, params| {
        Message::Request(Request::new(id.into(), method.into(), params))
    };
    let notify =
        |method: &str, params| Message::Notification(Notification::new(method.into(), params));
    let change = |version: i32, text: &str| {
        notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [{"text": text}]
            }),
        )
    };
    let format = |id| {
        request(
            id,
            "textDocument/formatting",
            json!({
                "textDocument": {"uri": uri},
                "options": {"tabSize": 2, "insertSpaces": true}
            }),
        )
    };
    for message in [
        request(0, "initialize", json!({"capabilities": {}})),
        notify("initialized", json!({})),
        notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": uri, "version": 1, "languageId": "kuai", "text": source
            }}),
        ),
        format(1),
        change(2, expected),
        format(2),
        change(3, include_str!("cases/invalid.ku")),
        format(3),
        change(4, "let x=1;\r\n"),
        format(4),
        change(5, "let x = 1;\r\n"),
        format(5),
        notify(
            "textDocument/didClose",
            json!({"textDocument":{"uri": uri}}),
        ),
        format(6),
        request(7, "shutdown", json!(null)),
        notify("exit", json!(null)),
    ] {
        message.write(child.stdin.as_mut().unwrap()).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let mut stdout = output.stdout.as_slice();
    let mut response = |id: i32| -> Response {
        let Some(Message::Response(reply)) = Message::read(&mut stdout).unwrap() else {
            panic!("expected response to request {id}")
        };
        assert_eq!(reply.id, id.into());
        reply
    };
    let capabilities = response(0).response_result.unwrap();
    assert_eq!(
        capabilities["capabilities"]["documentFormattingProvider"],
        true
    );
    let edits = response(1).response_result.unwrap();
    assert_eq!(edits[0]["newText"], expected);
    assert_eq!(
        edits[0]["range"]["end"],
        json!({"line":0, "character":source.encode_utf16().count()})
    );
    assert_eq!(response(2).response_result.unwrap(), json!([]));
    assert_eq!(
        response(3).response_result.unwrap_err().code,
        ErrorCode::RequestFailed as i32
    );
    let edits = response(4).response_result.unwrap();
    assert_eq!(edits[0]["newText"], "let x = 1;\n");
    assert_eq!(edits[0]["range"]["end"], json!({"line":1, "character":0}));
    assert_eq!(response(5).response_result.unwrap(), json!([]));
    assert!(response(6).response_result.is_err());
    assert!(response(7).response_result.is_ok());
}
