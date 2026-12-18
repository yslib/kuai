mod support;

use lsp_server::ErrorCode;
use serde_json::json;
use support::{URI, change, close, open, request, run};

#[test]
fn format_open_documents_over_stdio() {
    let source = include_str!("cases/format.ku").trim_end();
    let expected = "func f() {\n  let x = \"中文🐾\";\n}";
    let format = |id| {
        request(
            id,
            "textDocument/formatting",
            json!({
                "textDocument": {"uri": URI},
                "options": {"tabSize": 2, "insertSpaces": true}
            }),
        )
    };
    let mut session = run(
        json!({}),
        [
            open(source),
            format(1),
            change(2, expected),
            format(2),
            change(3, include_str!("cases/invalid.ku")),
            format(3),
            change(4, "let x=1;\r\n"),
            format(4),
            change(5, "let x = 1;\r\n"),
            format(5),
            close(),
            format(6),
        ],
    );
    assert_eq!(session.capabilities["documentFormattingProvider"], true);
    assert_eq!(session.diagnostics.len(), 6);
    assert!(
        !session.diagnostics[2]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let edits = session.response(1).response_result.unwrap();
    assert_eq!(edits[0]["newText"], expected);
    assert_eq!(
        edits[0]["range"]["end"],
        json!({"line":0, "character":source.encode_utf16().count()})
    );
    assert_eq!(session.response(2).response_result.unwrap(), json!([]));
    assert_eq!(
        session.response(3).response_result.unwrap_err().code,
        ErrorCode::RequestFailed as i32
    );
    let edits = session.response(4).response_result.unwrap();
    assert_eq!(edits[0]["newText"], "let x = 1;\n");
    assert_eq!(edits[0]["range"]["end"], json!({"line":1, "character":0}));
    assert_eq!(session.response(5).response_result.unwrap(), json!([]));
    assert!(session.response(6).response_result.is_err());
}
