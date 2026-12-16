//! Source-preserving formatter for Kuai.
//!
//! The compiler parser is the grammar authority. Formatting changes whitespace
//! only; comments, literal spellings, delimiters and even redundant parentheses
//! survive.

mod layout;

use std::fmt;
use syntax::cst::{self, Tree};
use syntax::diagnostic::Diagnostic;
use syntax::lexer::Token;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    pub line_width: usize,
    pub indent_width: usize,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            line_width: 100,
            indent_width: 4,
        }
    }
}

#[derive(Debug)]
pub enum FormatError {
    InvalidOptions,
    Syntax(Vec<Diagnostic>),
    /// The source cannot be laid out without violating the token contract.
    Invariant(&'static str),
    Render(std::io::Error),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOptions => write!(f, "width must be 20..=500 and indent 1..=16"),
            Self::Syntax(diagnostics) => {
                writeln!(f, "cannot format invalid Kuai syntax")?;
                for diagnostic in diagnostics {
                    writeln!(
                        f,
                        "  {:?} at bytes {}..{}: {}",
                        diagnostic.severity,
                        diagnostic.span.start,
                        diagnostic.span.end,
                        diagnostic.message
                    )?;
                }
                Ok(())
            }
            Self::Invariant(message) => write!(f, "formatter invariant failed: {message}"),
            Self::Render(error) => write!(f, "failed to render formatted source: {error}"),
        }
    }
}

impl std::error::Error for FormatError {}

/// Format a complete syntactically valid module. Invalid input is never rewritten.
///
/// The result uses LF and a final newline (unless the source has no tokens).
/// Line width is a layout target, not a hard limit for indivisible tokens.
pub fn format_source(source: &str, options: FormatOptions) -> Result<String, FormatError> {
    if !(20..=500).contains(&options.line_width) || !(1..=16).contains(&options.indent_width) {
        return Err(FormatError::InvalidOptions);
    }

    let parsed = cst::parse(source);
    if !parsed.is_ok() {
        return Err(FormatError::Syntax(parsed.diagnostics));
    }
    let tree = parsed.output.expect("successful parse");
    let formatted = layout::render(&tree, options)?;
    if formatted != source {
        verify(&tree, &formatted)?;
    }
    Ok(formatted)
}

// Check the result before handing it to an editor or writing it to disk.
// Compare exact spellings as well as parse structure. In particular, never
// silently fuse two tokens or drop a comma, a comment or a block semicolon.
fn verify(original: &Tree<'_>, formatted: &str) -> Result<(), FormatError> {
    let parsed = cst::parse(formatted);
    if !parsed.is_ok() {
        return Err(FormatError::Invariant("output no longer parses"));
    }
    let output = parsed.output.unwrap();
    fn spellings<'a>(tree: &'a Tree<'_>) -> impl Iterator<Item = (Token, &'a str)> {
        tree.tokens()
            .filter(|t| t.kind() != Token::Whitespace)
            .map(|t| (t.kind(), t.text()))
    }
    if !spellings(original).eq(spellings(&output)) || !original.same_structure(&output) {
        return Err(FormatError::Invariant("output changed tokens or syntax"));
    }
    Ok(())
}
