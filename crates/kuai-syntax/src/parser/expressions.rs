//! Expression grammar. Form is the small amount of context needed to
//! validate patterns and standalone blocks before AST lowering.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Form {
    Pattern,
    Block,
    Other,
}

impl Grammar<'_> {
    pub(super) fn parse_expr(&mut self) -> Form {
        self.parse_expr_bp(0)
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Form {
        self.try_parse_expr_bp(min_bp).unwrap_or_else(|| {
            if self.current_token.is_none() {
                self.report_error("Expected expression at end of input");
            } else {
                self.report_error(&format!(
                    "Unexpected token in expression: {:?}",
                    self.current_token
                ));
            }
            self.complete(self.mark(), K::Error);
            Form::Other
        })
    }

    fn try_parse_expr_bp(&mut self, min_bp: u8) -> Option<Form> {
        let start = self.mark();
        let left = self.parse_operand()?;
        Some(self.parse_continuations(start, left, min_bp))
    }

    pub(super) fn parse_block_operand(&mut self, start: Mark) -> Form {
        self.parse_block_with_attributes(start);
        self.parse_continuations(start, Form::Block, 0)
    }

    fn parse_continuations(&mut self, start: Mark, mut form: Form, min_bp: u8) -> Form {
        while let Some((left_bp, action)) = self.current_token.as_ref().and_then(operators::tail) {
            if left_bp < min_bp {
                break;
            }
            let suffix = self.mark();
            self.advance();
            let kind = match action {
                Tail::Binary { op, right_bp } => {
                    self.parse_expr_bp(right_bp);
                    K::Binary(op)
                }
                Tail::Conditional { right_bp } => {
                    // A conditional inside the guard requires parentheses.
                    if self.try_parse_expr_bp(left_bp + 1).is_none() {
                        self.report_error(
                            "Expected condition after 'if' in conditional expression",
                        );
                        self.complete(self.mark(), K::Error);
                    }
                    if !self.expect(Token::KwElse, "Expected 'else' in conditional expression") {
                        self.complete(self.mark(), K::Error);
                    } else if self.try_parse_expr_bp(right_bp).is_none() {
                        self.report_error("Expected expression after 'else'");
                        self.complete(self.mark(), K::Error);
                    }
                    K::Conditional
                }
                Tail::Member => {
                    self.parse_identifier();
                    K::Member
                }
                Tail::Index => {
                    self.parse_index_after_open();
                    self.complete(suffix, K::Indices);
                    K::Index
                }
                Tail::Call => {
                    self.parse_arguments_after_open(suffix);
                    K::Call
                }
                Tail::Qualified if self.check(Token::Lt) => {
                    self.parse_generic_argument_list();
                    let args = self.mark();
                    if !self.expect(Token::LParen, "Expected '(' after generic arguments") {
                        self.complete(start, K::Error);
                        return Form::Other;
                    }
                    self.parse_arguments_after_open(args);
                    K::Call
                }
                Tail::Qualified => {
                    self.parse_identifier();
                    K::Namespace
                }
            };
            self.complete(start, kind);
            form = Form::Other;
        }
        form
    }

    fn parse_operand(&mut self) -> Option<Form> {
        let mark = self.mark();
        if let Some((op, right_bp)) = self.current_token.as_ref().and_then(operators::prefix) {
            self.advance();
            // Only a directly negated literal may use the magnitude of i64::MIN.
            if matches!(op, Prefix::Negate)
                && self.check(Token::IntegerLiteral)
                && self.text() == "9223372036854775808"
                && self.peek() != Some(Token::Power)
            {
                let literal = self.mark();
                self.advance();
                self.complete(literal, K::Literal);
            } else {
                self.parse_expr_bp(right_bp);
            }
            let kind = match op {
                Prefix::Not => K::Not,
                Prefix::Negate => K::Negate,
                Prefix::ShapeOf => K::ShapeOf,
            };
            self.complete(mark, kind);
            return Some(Form::Other);
        }
        match self.current_token {
            Some(
                Token::IntegerLiteral
                | Token::FloatLiteral
                | Token::KwTrue
                | Token::KwFalse
                | Token::StringLiteral,
            ) => {
                let valid = match self.current_token {
                    Some(Token::IntegerLiteral) => self.text().parse::<i64>().is_ok(),
                    Some(Token::FloatLiteral) => {
                        self.text().parse::<f64>().is_ok_and(f64::is_finite)
                    }
                    _ => true,
                };
                if !valid {
                    self.report_error("Numeric literal is out of range");
                }
                self.advance();
                self.complete(mark, if valid { K::Literal } else { K::Error });
            }
            Some(Token::Identifier) => {
                self.parse_identifier();
                return Some(Form::Pattern);
            }
            Some(Token::LBrace | Token::At) => {
                self.parse_attributes();
                if !self.check(Token::LBrace) {
                    self.report_error("Expected a block after attribute in expression");
                    self.complete(mark, K::Error);
                } else {
                    self.parse_block_with_attributes(mark);
                    return Some(Form::Block);
                }
            }
            Some(Token::KwEnv) => {
                self.report_error("Environment declarations are not value expressions");
                if self.peek() == Some(Token::LBrace) {
                    self.advance();
                    self.synchronize_until(&[Token::Comma]);
                }
                self.complete(mark, K::Error);
            }
            Some(Token::LBracket) => self.parse_array_literal(),
            Some(Token::LParen) => return Some(self.parse_parenthesized_expr()),
            _ => return None,
        }
        Some(Form::Other)
    }

    fn parse_parenthesized_expr(&mut self) -> Form {
        let open = self.mark();
        self.advance();
        if self.eat(Token::RParen) {
            self.complete(open, K::Unit);
            return Form::Other;
        }
        let start = self.mark();
        let mut form = if self.check(Token::Comma) {
            self.report_error("Expected first tuple element before ','");
            self.complete(start, K::Error);
            Form::Other
        } else {
            self.parse_expr()
        };
        let kind = if self.check(Token::Pipe) {
            self.parse_qualified(start, Token::RParen);
            form = Form::Other;
            K::Generator
        } else if self.check(Token::Comma) {
            let mut pattern = form == Form::Pattern;
            while self.eat(Token::Comma) && !self.check(Token::RParen) {
                pattern &= self.parse_expr() == Form::Pattern;
            }
            form = if pattern { Form::Pattern } else { Form::Other };
            K::Tuple
        } else {
            K::Parens
        };
        self.expect(Token::RParen, "Expected ')' after expression");
        self.complete(open, kind);
        form
    }

    pub(super) fn parse_range_after_dots(&mut self, start: Mark) {
        self.parse_expr();
        if self.eat(Token::KwStep) {
            self.parse_expr();
        }
        self.complete(start, K::Range);
    }

    pub(super) fn parse_qualified(&mut self, start: Mark, close: Token) {
        self.expect(Token::Pipe, "Expected '|' before qualifiers");
        if self.check(close) {
            self.report_error("Expected a qualifier after '|'");
            self.complete(start, K::Qualified);
            return;
        }
        let mut has_generator = false;
        while self.current_token.is_some() && !self.check(close) {
            let begin = self.mark();
            let is_let = self.eat(Token::KwLet);
            let head_start = self.span().start;
            let head = if is_let && self.check(Token::LBracket) {
                self.parse_shape_pattern();
                Form::Pattern
            } else {
                self.parse_expr()
            };
            let kind = if is_let || self.check(Token::KwIn) {
                if head != Form::Pattern {
                    let end = self.tree.span(self.end).start;
                    self.diagnostics.push(Diagnostic::error(
                        Severity::Error,
                        head_start..end.max(head_start),
                        "Expected name or tuple of names in qualifier binding".into(),
                    ));
                }
                if is_let {
                    self.expect(Token::Assign, "Expected '=' in qualifier binding");
                    self.parse_expr();
                } else {
                    self.advance();
                    has_generator = true;
                    let range = self.mark();
                    self.parse_expr();
                    if self.eat(Token::DoubleDot) {
                        self.parse_range_after_dots(range);
                    }
                }
                if head != Form::Pattern {
                    K::Error
                } else if is_let {
                    K::LetQualifier
                } else {
                    K::Bind
                }
            } else {
                K::Filter
            };
            self.complete(begin, kind);
            if !self.eat(Token::Comma) {
                break;
            }
        }
        if !has_generator {
            self.report_error("A qualified expression requires at least one generator");
        }
        self.complete(start, K::Qualified);
    }

    fn parse_array_literal(&mut self) {
        let array = self.mark();
        self.advance();
        let mut row = self.mark();
        let mut first = true;
        while !self.check(Token::RBracket) && self.current_token.is_some() {
            if self.check(Token::SemiColon) {
                self.complete(row, K::Row);
                self.advance();
                row = self.mark();
                first = false;
                continue;
            }
            let before = self.cursor;
            let item = self.mark();
            self.parse_expr();
            if self.cursor == before {
                break;
            }
            if self.check(Token::Pipe) {
                if !first {
                    self.report_error("A comprehension must have exactly one body expression");
                }
                self.parse_qualified(item, Token::RBracket);
                self.expect(Token::RBracket, "Expected ']' after comprehension");
                self.complete(array, K::Comprehension);
                return;
            }
            first = false;
            self.eat(Token::Comma);
        }
        self.complete(row, K::Row);
        self.expect(Token::RBracket, "Expected ']' at end of array literal");
        self.complete(array, K::Tensor);
    }

    fn parse_index_after_open(&mut self) {
        const BOUNDARIES: &[Token] = &[
            Token::Comma,
            Token::RBracket,
            Token::RParen,
            Token::RBrace,
            Token::SemiColon,
            Token::Pipe,
        ];
        let mut first = true;
        while !self.check(Token::RBracket) && self.current_token.is_some() {
            let item = self.mark();
            if first && self.check(Token::Pipe) {
                self.report_error("Expected an index expression before '|'");
                self.complete(item, K::Error);
            } else {
                self.parse_expr();
            }
            if self.check(Token::Pipe) {
                // A top-level comma already committed us to a selector list.
                if !first {
                    self.report_error(
                        "Use a tuple body A[(i,j) | ...] or parenthesize the generator A[i,(j | ...)]",
                    );
                }
                self.parse_qualified(item, Token::RBracket);
                break;
            }
            if let Some(token) = &self.current_token
                && !BOUNDARIES.contains(token)
            {
                self.report_error("Expected ',' or ']' after index expression");
                self.synchronize_until(BOUNDARIES);
            }
            if !self.eat(Token::Comma) {
                break;
            }
            first = false;
        }
        self.expect(Token::RBracket, "Expected ']' at end of index access");
    }
}
