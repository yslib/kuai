//! Convert one immutable document revision to editor-facing protocol results.

use kuaifmt::{FormatError, FormatOptions, format_source};
use lsp_types::{
    Diagnostic, DiagnosticSeverity, DocumentSymbol, DocumentSymbolResponse, FoldingRange,
    FoldingRangeClientCapabilities, FormattingOptions, Location, Position, SelectionRange,
    SymbolInformation, SymbolKind, TextEdit, Uri,
};
use syntax::diagnostic::Severity;

use crate::analysis::{Symbol, SymbolKind as Kind};
use crate::document::Document;

pub fn diagnostics(doc: &Document) -> Vec<Diagnostic> {
    doc.analysis
        .diagnostics
        .iter()
        .map(|d| Diagnostic {
            range: doc.range(&d.span),
            message: d.message.clone(),
            severity: Some(match d.severity {
                Severity::Error => DiagnosticSeverity::ERROR,
                Severity::Warning => DiagnosticSeverity::WARNING,
                Severity::Hint => DiagnosticSeverity::HINT,
            }),
            source: Some("kuai-syntax".into()),
            ..Diagnostic::default()
        })
        .collect()
}

fn symbol_kind(symbol: &Symbol) -> SymbolKind {
    match symbol.kind {
        Kind::Function => SymbolKind::FUNCTION,
        Kind::Struct => SymbolKind::STRUCT,
        Kind::Field => SymbolKind::FIELD,
        Kind::Environment => SymbolKind::NAMESPACE,
        Kind::Binding => SymbolKind::PROPERTY,
        Kind::Dimension | Kind::Variable => SymbolKind::VARIABLE,
    }
}

pub fn document_symbols(doc: &Document, uri: &Uri, hierarchical: bool) -> DocumentSymbolResponse {
    let symbols = &doc.analysis.symbols;
    if hierarchical {
        DocumentSymbolResponse::Nested(symbols.iter().map(|s| nested_symbol(doc, s)).collect())
    } else {
        let mut entries = Vec::new();
        for symbol in symbols {
            flat_symbols(doc, uri, symbol, None, &mut entries);
        }
        DocumentSymbolResponse::Flat(entries)
    }
}

#[allow(deprecated)] // lsp-types requires an explicit value for the legacy field.
fn nested_symbol(doc: &Document, symbol: &Symbol) -> DocumentSymbol {
    DocumentSymbol {
        name: doc.text[symbol.name.clone()].to_owned(),
        detail: None,
        kind: symbol_kind(symbol),
        tags: None,
        deprecated: None,
        range: doc.range(&symbol.range),
        selection_range: doc.range(&symbol.name),
        children: (!symbol.children.is_empty()).then(|| {
            symbol
                .children
                .iter()
                .map(|child| nested_symbol(doc, child))
                .collect()
        }),
    }
}

#[allow(deprecated)]
fn flat_symbols(
    doc: &Document,
    uri: &Uri,
    symbol: &Symbol,
    container: Option<&str>,
    entries: &mut Vec<SymbolInformation>,
) {
    let name = &doc.text[symbol.name.clone()];
    entries.push(SymbolInformation {
        name: name.to_owned(),
        kind: symbol_kind(symbol),
        tags: None,
        deprecated: None,
        location: Location::new(uri.clone(), doc.range(&symbol.name)),
        container_name: container.map(str::to_owned),
    });
    for child in &symbol.children {
        flat_symbols(doc, uri, child, Some(name), entries);
    }
}

pub fn folding_ranges(
    doc: &Document,
    client: &FoldingRangeClientCapabilities,
) -> Vec<FoldingRange> {
    let lines_only = client.line_folding_only.unwrap_or(false);
    let mut folds = Vec::new();
    for span in &doc.analysis.folds {
        let range = doc.range(span);
        if range.start.line == range.end.line {
            continue;
        }
        // In line-only editors keep the closing delimiter (e.g. "} else {") visible.
        let end_line = range.end.line - u32::from(lines_only);
        if end_line > range.start.line {
            folds.push(FoldingRange {
                start_line: range.start.line,
                start_character: (!lines_only).then_some(range.start.character),
                end_line,
                end_character: (!lines_only).then_some(range.end.character),
                ..FoldingRange::default()
            });
        }
    }
    // Prefer outer ranges when a client imposes a limit.
    folds.sort_by_key(|f| {
        (
            f.start_line,
            f.start_character,
            std::cmp::Reverse(f.end_line),
        )
    });
    folds.dedup();
    if let Some(limit) = client.range_limit {
        folds.truncate(limit as usize);
    }
    folds
}

pub fn selection_range(doc: &Document, position: Position) -> Option<SelectionRange> {
    let offset = doc.offset(position)?;
    let mut spans = doc.analysis.selection_ranges(offset);
    // Bound recursive JSON nesting for long operator chains, retaining the file.
    let file = spans.pop()?;
    let mut selection = SelectionRange {
        range: doc.range(&file),
        parent: None,
    };
    for span in spans.iter().take(48).rev() {
        selection = SelectionRange {
            range: doc.range(span),
            parent: Some(Box::new(selection)),
        };
    }
    Some(selection)
}

pub fn format_document(
    doc: &Document,
    options: FormattingOptions,
) -> Result<Vec<TextEdit>, FormatError> {
    let source = &doc.text;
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
    let range = doc.range(&(0..source.len()));
    Ok(vec![TextEdit::new(range, text)])
}
