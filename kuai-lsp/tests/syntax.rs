mod support;

use lsp_server::{ErrorCode, Message};
use serde_json::{Value, json};
use support::{URI, change, close, notify, open, request, run};

fn symbols(id: i32) -> Message {
    request(
        id,
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": URI}}),
    )
}

fn folds(id: i32) -> Message {
    request(
        id,
        "textDocument/foldingRange",
        json!({"textDocument": {"uri": URI}}),
    )
}

fn position(line: u32, col: u32) -> Value {
    json!({"line":line, "character":col})
}

fn range(start: (u32, u32), end: (u32, u32)) -> Value {
    json!({"start": position(start.0, start.1), "end": position(end.0, end.1)})
}

#[test]
fn only_syntax_errors_are_published_for_the_current_revision() {
    let mut session = run(
        json!({"publishDiagnostics":{"versionSupport":true}}),
        [
            open("// draft\r\nlet y = \"🐾\" + ;\r\nfunc after() {}"),
            symbols(1),
            change(3, "let x: i32 = unknown(\"unresolved\");"),
            change(2, "let broken = ;"),
            symbols(2),
            change(4, "func unfinished() {"),
            close(),
            change(5, "let ignored = 1;"),
            symbols(3),
        ],
    );
    assert_eq!(session.capabilities["positionEncoding"], "utf-16");
    assert_eq!(session.diagnostics.len(), 4);
    let first = &session.diagnostics[0];
    assert_eq!(first["version"], 1);
    assert_eq!(first["uri"], URI);
    let errors = first["diagnostics"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["severity"], 1);
    assert_eq!(errors[0]["source"], "kuai-syntax");
    assert_eq!(errors[0]["range"], range((1, 15), (1, 16)));
    assert!(!errors[0]["message"].as_str().unwrap().is_empty());
    assert_eq!(
        session.diagnostics[1],
        json!({"uri":URI,"version":3,"diagnostics":[]})
    );
    assert_eq!(
        session.diagnostics[2]["diagnostics"][0]["range"],
        range((0, 19), (0, 19))
    );
    assert_eq!(session.diagnostics[3], json!({"uri":URI,"diagnostics":[]}));

    let partial = session.response(1).response_result.unwrap();
    assert_eq!(partial.as_array().unwrap().last().unwrap()["name"], "after");
    let fixed = session.response(2).response_result.unwrap();
    assert_eq!(fixed[0]["name"], "x");
    assert_eq!(
        session.response(3).response_result.unwrap_err().code,
        ErrorCode::InvalidParams as i32
    );
}

#[test]
fn outline_includes_names_and_members_without_resolving_paths() {
    let src = "dim N, M;
struct Pair { x: f32, y: f32 }
env Math { ..Base; add = std::add; }
@kernel
func run() { let local = unknown(); }
let global = 1;
func external();";
    let mut session = run(
        json!({"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}),
        [open(src), symbols(1)],
    );
    assert_eq!(session.capabilities["documentSymbolProvider"], true);
    assert_eq!(session.diagnostics[0]["diagnostics"], json!([]));
    let result = session.response(1).response_result.unwrap();
    let items = result.as_array().unwrap();
    let names: Vec<_> = items.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["N", "M", "Pair", "Math", "run", "global", "external"]
    );
    assert_eq!(items[2]["children"][1]["name"], "y");
    assert_eq!(items[3]["children"].as_array().unwrap().len(), 1);
    assert_eq!(items[3]["children"][0]["name"], "add");
    assert_eq!(items[4]["range"]["start"], position(3, 0));
    assert_eq!(items[4]["selectionRange"], range((4, 5), (4, 8)));
    assert!(items[4].get("children").is_none());

    let mut flat = run(json!({}), [open(src), symbols(1)]);
    let items = flat.response(1).response_result.unwrap();
    assert_eq!(items[3]["containerName"], "Pair");
    assert_eq!(items[3]["location"]["uri"], URI);
    assert_eq!(items[3]["location"]["range"], range((1, 14), (1, 15)));
}

#[test]
fn fold_matched_delimiters_and_respect_client_limits() {
    let src = "func run() {\n    let x = f(\n        \"}\" // ]\n    );\n}\n";
    let mut session = run(
        json!({}),
        [
            open(src),
            folds(1),
            change(
                2,
                "func outer() {\n   if true {\n      let x=2;\n   }\nfunc after() {}",
            ),
            folds(2),
        ],
    );
    assert_eq!(session.capabilities["foldingRangeProvider"], true);
    assert_eq!(
        session.response(1).response_result.unwrap(),
        json!([
            {"startLine":0,"startCharacter":12,"endLine":4,"endCharacter":0},
            {"startLine":1,"startCharacter":14,"endLine":3,"endCharacter":4}
        ])
    );
    let partial = session.response(2).response_result.unwrap();
    assert_eq!(partial.as_array().unwrap().len(), 1);
    assert_eq!(partial[0]["startLine"], 1);

    let mut limited = run(
        json!({"foldingRange":{"lineFoldingOnly":true,"rangeLimit":1}}),
        [open(src), folds(1)],
    );
    assert_eq!(
        limited.response(1).response_result.unwrap(),
        json!([{"startLine":0,"endLine":3}])
    );
}

#[test]
fn selection_walks_from_token_to_file_for_each_cursor() {
    let select = |id, positions| {
        request(
            id,
            "textDocument/selectionRange",
            json!({"textDocument":{"uri":URI},"positions":positions}),
        )
    };
    let mut session = run(
        json!({}),
        [
            open("func f() {\r\n    let a = \"中🐾\";\r\n    a + 2\r\n}\r\n"),
            select(1, vec![position(2, 4), position(1, 14), position(4, 0)]),
            select(2, vec![position(1, 15)]),
            change(2, ""),
            select(3, vec![position(0, 0)]),
        ],
    );
    assert_eq!(session.capabilities["selectionRangeProvider"], true);
    let selections = session.response(1).response_result.unwrap();
    let mut path = Vec::new();
    let mut current = &selections[0];
    while !current.is_null() {
        path.push(current["range"].clone());
        current = &current["parent"];
    }
    assert_eq!(
        path,
        [
            range((2, 4), (2, 5)),
            range((2, 4), (2, 9)),
            range((0, 9), (3, 1)),
            range((0, 0), (3, 1)),
            range((0, 0), (4, 0))
        ]
    );
    assert_eq!(selections[1]["range"], range((1, 12), (1, 17)));
    assert_eq!(selections[2]["range"], range((0, 0), (4, 0)));
    assert_eq!(
        session.response(2).response_result.unwrap_err().code,
        ErrorCode::InvalidParams as i32
    );
    assert_eq!(
        session.response(3).response_result.unwrap(),
        json!([{"range":range((0,0),(0,0))}])
    );
}

#[test]
fn documents_are_isolated_and_bad_requests_do_not_break_sync() {
    let second = "file:///second.ku";
    let mut session = run(
        json!({}),
        [
            open("func good() {}"),
            notify(
                "textDocument/didOpen",
                json!({"textDocument":{
                    "uri":second,"version":1,"languageId":"kuai","text":"let x = ;"
                }}),
            ),
            request(1, "textDocument/documentSymbol", json!({})),
            request(2, "textDocument/definition", json!({})),
            symbols(3),
        ],
    );
    assert_eq!(session.diagnostics[1]["uri"], second);
    assert_eq!(
        session.response(1).response_result.unwrap_err().code,
        ErrorCode::InvalidParams as i32
    );
    assert_eq!(
        session.response(2).response_result.unwrap_err().code,
        ErrorCode::MethodNotFound as i32
    );
    assert_eq!(
        session.response(3).response_result.unwrap()[0]["name"],
        "good"
    );
}
