use std::collections::HashMap;
use std::error::Error;

use kuaifmt::{FormatError, FormatOptions, format_source};
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Notification as _,
};
use lsp_types::request::{Formatting, Request as _};
use lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DocumentFormattingParams, FormattingOptions, OneOf, Position, Range, ServerCapabilities,
    TextDocumentSyncKind, TextDocumentSyncOptions, TextEdit, Uri,
};

fn main() -> Result<(), Box<dyn Error>> {
    let (connection, threads) = Connection::stdio();
    let capabilities = ServerCapabilities {
        text_document_sync: Some(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::FULL),
                ..Default::default()
            }
            .into(),
        ),
        document_formatting_provider: Some(OneOf::Left(true)),
        ..Default::default()
    };
    connection.initialize(serde_json::to_value(capabilities)?)?;

    let mut server = Server::default();
    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection.handle_shutdown(&request)? {
                    break;
                }
                connection.sender.send(server.request(request).into())?;
            }
            Message::Notification(notification) => {
                if let Err(error) = server.notify(notification) {
                    eprintln!("Invalid notification: {error}");
                }
            }
            Message::Response(_) => {}
        }
    }
    drop(connection);
    threads.join()?;
    Ok(())
}

#[derive(Default)]
struct Server {
    documents: HashMap<Uri, String>,
}

impl Server {
    fn notify(&mut self, notification: Notification) -> serde_json::Result<()> {
        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                let params: DidOpenTextDocumentParams =
                    serde_json::from_value(notification.params)?;
                let doc = params.text_document;
                self.documents.insert(doc.uri, doc.text);
            }
            DidChangeTextDocument::METHOD => {
                let params: DidChangeTextDocumentParams =
                    serde_json::from_value(notification.params)?;
                // With full sync, the last change is the complete buffer.
                if let Some(text) = self.documents.get_mut(&params.text_document.uri)
                    && let Some(change) = params.content_changes.into_iter().last()
                    && change.range.is_none()
                {
                    *text = change.text;
                }
            }
            DidCloseTextDocument::METHOD => {
                let params: DidCloseTextDocumentParams =
                    serde_json::from_value(notification.params)?;
                self.documents.remove(&params.text_document.uri);
            }
            _ => {}
        }
        Ok(())
    }

    fn request(&self, request: Request) -> Response {
        let Request { id, method, params } = request;
        if method != Formatting::METHOD {
            return Response::new_err(id, ErrorCode::MethodNotFound as i32, method);
        }
        let params: DocumentFormattingParams = match serde_json::from_value(params) {
            Ok(params) => params,
            Err(e) => return Response::new_err(id, ErrorCode::InvalidParams as i32, e.to_string()),
        };
        let Some(source) = self.documents.get(&params.text_document.uri) else {
            return Response::new_err(
                id,
                ErrorCode::InvalidParams as i32,
                "Document is not open".into(),
            );
        };
        match format_document(source, params.options) {
            Ok(edits) => Response::new_ok(id, edits),
            Err(error) => Response::new_err(id, ErrorCode::RequestFailed as i32, error.to_string()),
        }
    }
}

fn format_document(source: &str, options: FormattingOptions) -> Result<Vec<TextEdit>, FormatError> {
    let mut text = format_source(
        source,
        FormatOptions {
            indent_width: options.tab_size as usize,
            ..FormatOptions::default()
        },
    )?;
    // Leave line endings to the editor unless it requests a final newline.
    if !source.ends_with('\n') && !options.insert_final_newline.unwrap_or(false) {
        text.pop();
    }
    if source.ends_with('\n') == text.ends_with('\n') && source.lines().eq(text.lines()) {
        return Ok(Vec::new());
    }
    let range = Range::new(Position::default(), end_position(source));
    Ok(vec![TextEdit::new(range, text)])
}

// LSP defaults to UTF-16. A trailing newline puts EOF on the next line.
fn end_position(source: &str) -> Position {
    let mut lines = source.split('\n');
    let last = lines.next_back().unwrap();
    Position::new(lines.count() as u32, last.encode_utf16().count() as u32)
}
