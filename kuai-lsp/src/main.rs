mod analysis;
mod document;
mod handlers;
mod server;

use std::error::Error;

use lsp_server::{Connection, Message};
use lsp_types::{
    FoldingRangeProviderCapability, InitializeParams, OneOf, PositionEncodingKind,
    SelectionRangeProviderCapability, ServerCapabilities, TextDocumentSyncKind,
    TextDocumentSyncOptions,
};

use server::Server;

fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::FULL),
                ..Default::default()
            }
            .into(),
        ),
        document_formatting_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        folding_range_provider: Some(FoldingRangeProviderCapability::Simple(true)),
        selection_range_provider: Some(SelectionRangeProviderCapability::Simple(true)),
        ..Default::default()
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let (connection, threads) = Connection::stdio();
    let params = connection.initialize(serde_json::to_value(capabilities())?)?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let mut server = Server::new(params.capabilities.text_document.unwrap_or_default());
    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection.handle_shutdown(&request)? {
                    break;
                }
                connection.sender.send(server.request(request).into())?;
            }
            Message::Notification(notification) => match server.notify(notification) {
                Ok(Some(outgoing)) => connection.sender.send(outgoing.into())?,
                Ok(None) => {}
                Err(error) => eprintln!("Invalid notification: {error}"),
            },
            Message::Response(_) => {}
        }
    }
    drop(connection);
    threads.join()?;
    Ok(())
}
