//! Syntax facts for one buffer revision. The CST borrows the input, so keep
//! only owned diagnostics and byte ranges after parsing. No protocol types here.

use syntax::ast::Span;
use syntax::cst::{self, Element, Kind, Node};
use syntax::diagnostic::Diagnostic;
use syntax::lexer::Token;

pub struct Analysis {
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<Symbol>,
    pub folds: Vec<Span>,
    selections: Vec<Span>,
    file: Span,
}

pub struct Symbol {
    pub kind: SymbolKind,
    pub name: Span,
    pub range: Span,
    pub children: Vec<Symbol>,
}

pub enum SymbolKind {
    Function,
    Struct,
    Field,
    Environment,
    Binding,
    Dimension,
    Variable,
}

impl Analysis {
    pub fn new(text: &str) -> Self {
        let parsed = cst::parse(text);
        let mut analysis = Self {
            diagnostics: parsed.diagnostics,
            symbols: Vec::new(),
            folds: Vec::new(),
            selections: Vec::new(),
            file: 0..text.len(),
        };
        // Error recovery can still produce useful declarations and subtrees.
        if let Some(tree) = parsed.output {
            analysis.symbols = outline(tree.root());
            analysis.selections.extend(
                tree.tokens()
                    .filter(|token| token.kind() != Token::Whitespace)
                    .map(|token| token.span()),
            );
            for node in tree.postorder() {
                if let Some(fold) = fold_interior(node) {
                    analysis.folds.push(fold);
                }
                let span = node.span();
                if !span.is_empty() {
                    analysis.selections.push(span);
                }
            }
        }
        analysis
    }

    pub fn selection_ranges(&self, offset: usize) -> Vec<Span> {
        // A token followed by its ancestors in postorder is already a path
        // from the smallest selection outwards. Several nodes can share a span.
        let mut ranges: Vec<_> = self
            .selections
            .iter()
            .filter(|span| {
                span.contains(&offset) || (offset == self.file.end && span.end == offset)
            })
            .cloned()
            .collect();
        ranges.push(self.file.clone());
        ranges.dedup();
        ranges
    }
}

fn outline(root: Node<'_>) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    for stmt in root
        .children()
        .filter(|node| node.kind() == Kind::Statement)
    {
        // Leading attributes belong to the statement, before its declaration.
        let Some(decl) = stmt.children().next_back() else {
            continue;
        };
        if decl.kind() == Kind::Dimensions {
            symbols.extend(decl.children().filter_map(symbol));
        } else if let Some(mut item) = symbol(decl) {
            item.range = stmt.span();
            symbols.push(item);
        }
    }
    symbols
}

fn symbol(node: Node<'_>) -> Option<Symbol> {
    let kind = match node.kind() {
        Kind::Function => SymbolKind::Function,
        Kind::Struct => SymbolKind::Struct,
        Kind::Field => SymbolKind::Field,
        Kind::Environment => SymbolKind::Environment,
        Kind::Binding => SymbolKind::Binding,
        Kind::Dimension => SymbolKind::Dimension,
        Kind::Let => SymbolKind::Variable,
        _ => return None,
    };
    let header = if node.kind() == Kind::Function {
        node.children()
            .find(|child| child.kind() == Kind::Prototype)?
    } else {
        node
    };
    // A missing declaration name must not borrow a name from its initializer.
    let name = header
        .children()
        .next()
        .filter(|n| n.kind() == Kind::Name)?;
    let children = node
        .children()
        .filter(|n| matches!(n.kind(), Kind::Fields | Kind::Members))
        .flat_map(|n| n.children())
        .filter_map(symbol)
        .collect();
    Some(Symbol {
        kind,
        name: name.span(),
        range: node.span(),
        children,
    })
}

fn fold_interior(node: Node<'_>) -> Option<Span> {
    // Both delimiters must be direct children. An incomplete outer block
    // must never consume the closing brace of a nested block.
    let mut elements = node.elements();
    let Element::Token(open) = elements.next()? else {
        return None;
    };
    let close = match open.kind() {
        Token::LBrace => Token::RBrace,
        Token::LBracket => Token::RBracket,
        Token::LParen => Token::RParen,
        _ => return None,
    };
    let Element::Token(last) = elements.last()? else {
        return None;
    };
    (last.kind() == close).then(|| open.span().end..last.span().start)
}
