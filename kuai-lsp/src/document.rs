//! A single open document, including its LSP UTF-16 coordinate mapping.

use lsp_types::{Position, Range};
use syntax::ast::Span;

use crate::analysis::Analysis;

pub struct Document {
    pub version: i32,
    pub text: String,
    pub analysis: Analysis,
    line_starts: Vec<usize>,
    wide: Vec<Boundary>,
}

// At a scalar boundary the two offsets advance together until the next
// non-ASCII character. Store one checkpoint after each such character.
struct Boundary {
    byte: usize,
    utf16: usize,
}

impl Document {
    pub fn new(version: i32, text: String) -> Self {
        let mut line_starts = vec![0];
        let mut wide = vec![Boundary { byte: 0, utf16: 0 }];
        let mut utf16 = 0;
        for (i, ch) in text.char_indices() {
            utf16 += ch.len_utf16();
            if !ch.is_ascii() {
                wide.push(Boundary {
                    byte: i + ch.len_utf8(),
                    utf16,
                });
            } else if ch == '\n' || (ch == '\r' && text.as_bytes().get(i + 1) != Some(&b'\n')) {
                line_starts.push(i + 1);
            }
        }
        Self {
            version,
            analysis: Analysis::new(&text),
            text,
            line_starts,
            wide,
        }
    }

    fn line_end(&self, index: usize) -> usize {
        let Some(&end) = self.line_starts.get(index + 1) else {
            return self.text.len();
        };
        let start = self.line_starts[index];
        start + self.text[start..end].trim_end_matches(['\r', '\n']).len()
    }

    fn utf16_offset(&self, byte: usize) -> usize {
        let i = self.wide.partition_point(|p| p.byte <= byte) - 1;
        let base = &self.wide[i];
        base.utf16 + (byte - base.byte)
    }

    pub fn position(&self, offset: usize) -> Position {
        let index = self.line_starts.partition_point(|&start| start <= offset) - 1;
        let offset = offset.min(self.line_end(index));
        let column = self.utf16_offset(offset) - self.utf16_offset(self.line_starts[index]);
        Position::new(index as u32, column as u32)
    }

    pub fn range(&self, span: &Span) -> Range {
        Range::new(self.position(span.start), self.position(span.end))
    }

    pub fn offset(&self, position: Position) -> Option<usize> {
        let index = position.line as usize;
        let start = *self.line_starts.get(index)?;
        let utf16 = self
            .utf16_offset(start)
            .saturating_add(position.character as usize);
        // LSP clamps characters beyond the end of the line.
        let utf16 = utf16.min(self.utf16_offset(self.line_end(index)));
        let i = self.wide.partition_point(|p| p.utf16 <= utf16) - 1;
        let base = &self.wide[i];
        let byte = base.byte + (utf16 - base.utf16);
        // A position between the two halves of a surrogate pair is invalid.
        self.text.is_char_boundary(byte).then_some(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_use_utf16_and_exclude_line_endings() {
        let doc = Document::new(1, "//中文🐾\r\nx\ny\r".into());
        for (line, col, byte) in [
            (0, 0, 0),
            (0, 4, 8),
            (0, 6, 12),
            (1, 0, 14),
            (2, 1, 17),
            (3, 0, 18),
        ] {
            let pos = Position::new(line, col);
            assert_eq!(doc.position(byte), pos);
            assert_eq!(doc.offset(pos), Some(byte));
        }
        assert_eq!(doc.position(13), Position::new(0, 6));
        assert_eq!(doc.offset(Position::new(0, 99)), Some(12));
        assert_eq!(doc.offset(Position::new(0, 5)), None);
        assert_eq!(doc.offset(Position::new(4, 0)), None);
    }

    #[test]
    fn mixed_width_characters_round_trip_across_lines() {
        let text = "// 💡中文 a𐐀\n//é🐾🌱z\n";
        let doc = Document::new(1, text.into());
        for (byte, _) in text.char_indices() {
            let prefix = &text[..byte];
            let line = prefix.matches('\n').count() as u32;
            let column = prefix.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
            let pos = Position::new(line, column);
            assert_eq!(doc.position(byte), pos);
            assert_eq!(doc.offset(pos), Some(byte));
        }
    }
}
