mod attributes;
mod expressions;
mod types;

use crate::ast::{Module, PrimitiveType, Span};
use crate::cst::{self, Builder, Kind as K, Mark, Tree};
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use crate::lexer::Token;
use crate::name::Interner;
use crate::operators::{self, Prefix, Tail};
use expressions::Form;
use std::borrow::Cow;

pub trait FromToken {
    fn from_token(token: Token) -> Self;
}

impl PrimitiveType {
    pub fn from_token(token: &Token) -> Option<Self> {
        match token {
            Token::TypeBool => Some(PrimitiveType::Bool),
            Token::TypeChar => Some(PrimitiveType::Char),
            Token::TypeI8 => Some(PrimitiveType::I8),
            Token::TypeI16 => Some(PrimitiveType::I16),
            Token::TypeI32 => Some(PrimitiveType::I32),
            Token::TypeI64 => Some(PrimitiveType::I64),
            Token::TypeF32 => Some(PrimitiveType::F32),
            Token::TypeF64 => Some(PrimitiveType::F64),
            _ => None,
        }
    }
}

/// Compiler entry point. Syntax-only consumers can use `cst::parse` directly.
pub struct Parser<'source> {
    source: &'source str,
    interner: &'source mut Interner,
}

impl<'source> Parser<'source> {
    pub fn new(source: &'source str, interner: &'source mut Interner) -> Self {
        Self { source, interner }
    }

    pub fn parse(&mut self) -> CompileResult<Module> {
        cst::parse(self.source).map(|tree| tree.lower(self.interner))
    }
}

pub(crate) fn parse_cst(source: Cow<'_, str>) -> CompileResult<Tree<'_>> {
    let mut parser = Grammar {
        tree: Builder::new(source),
        cursor: 0,
        end: 0,
        current_token: None,
        diagnostics: Vec::new(),
    };
    parser.advance();
    parser.module();
    CompileResult::with_diagnostics(parser.tree.finish(), parser.diagnostics)
}

struct Grammar<'s> {
    tree: Builder<'s>,
    cursor: usize,
    // Exclusive end of the last consumed significant token, before any trivia.
    end: usize,
    current_token: Option<Token>,
    diagnostics: Vec<Diagnostic>,
}

impl Grammar<'_> {
    fn mark(&self) -> Mark {
        self.tree.mark(self.cursor)
    }

    fn complete(&mut self, mark: Mark, kind: K) {
        self.tree.complete(mark, self.end, kind);
    }

    fn span(&self) -> Span {
        self.tree.span(self.cursor)
    }

    fn text(&self) -> &str {
        self.tree.text(self.cursor)
    }

    fn ahead(&self) -> impl Iterator<Item = Token> + '_ {
        (self.cursor + 1..)
            .map_while(|i| self.tree.kind(i))
            .filter(|t| !matches!(t, Token::Whitespace | Token::Comment))
    }

    fn peek(&self) -> Option<Token> {
        self.ahead().next()
    }

    fn advance(&mut self) {
        if self.current_token.is_some() {
            self.cursor += 1;
            self.end = self.cursor;
        }
        loop {
            match self.tree.kind(self.cursor) {
                Some(Token::Whitespace | Token::Comment) => {}
                Some(Token::Invalid) => self.report_error("Invalid token"),
                token => {
                    self.current_token = token;
                    break;
                }
            }
            self.cursor += 1;
        }
    }

    fn synchronize_until(&mut self, stops: &[Token]) {
        self.skip_nested_until(stops, &[Token::KwLet, Token::At, Token::Pipe]);
    }

    // A malformed member, unlike an expression, can contain an entire
    // misplaced statement. The caller chooses which tokens can resume parsing.
    fn skip_nested_until(&mut self, stops: &[Token], resume: &[Token]) {
        let mut closers = Vec::new();
        while let Some(token) = self.current_token.as_ref() {
            if matches!(token, Token::KwFunc | Token::KwStruct)
                || (*token == Token::KwEnv && self.peek() == Some(Token::Identifier))
            {
                break;
            }
            if closers.is_empty()
                && (stops.contains(token) || resume.contains(token) || *token == Token::SemiColon)
            {
                break;
            }
            match token {
                Token::LBrace => closers.push(Token::RBrace),
                Token::LBracket => closers.push(Token::RBracket),
                Token::LParen => closers.push(Token::RParen),
                Token::RBrace | Token::RBracket | Token::RParen => {
                    if closers.last() != Some(token) {
                        break;
                    }
                    closers.pop();
                }
                _ => {}
            }
            self.advance();
        }
    }

    fn eat(&mut self, token: Token) -> bool {
        if !self.check(token) {
            return false;
        }
        self.advance();
        true
    }

    fn check(&self, token: Token) -> bool {
        self.current_token == Some(token)
    }

    fn expect(&mut self, token: Token, msg: &str) -> bool {
        if self.eat(token) {
            return true;
        }
        self.report_error(msg);
        false
    }

    fn report_error(&mut self, msg: &str) {
        let mut diagnostic = Diagnostic::error(Severity::Error, self.span(), msg.to_string());
        diagnostic.unexpected_eof = self.tree.kind(self.cursor).is_none();
        self.diagnostics.push(diagnostic);
    }

    fn module(&mut self) {
        let header = self.at_file_header();
        if header {
            self.parse_file_env();
        }
        while self.current_token.is_some() {
            if self.eat(Token::SemiColon) {
                continue;
            }
            if self.at_file_header() {
                self.report_error(if header {
                    "Repeated file environment header"
                } else {
                    "File environment header must come first"
                });
                let bad = self.mark();
                self.parse_file_env();
                self.complete(bad, K::Error);
                continue;
            }
            let before = self.cursor;
            self.parse_stmt(false);
            // Only the file root may discard a stray closing delimiter.
            if self.cursor == before {
                self.advance();
            }
        }
    }

    fn at_file_header(&self) -> bool {
        self.check(Token::At) && self.peek() == Some(Token::Bang)
    }

    fn parse_identifier(&mut self) {
        let mark = self.mark();
        if self.eat(Token::Identifier) {
            self.complete(mark, K::Name);
        } else {
            self.report_error(&format!(
                "Expected identifier, got {:?}",
                self.current_token
            ));
            self.complete(mark, K::Error);
        }
    }

    fn parse_param_list(&mut self) {
        let list = self.mark();
        if self.expect(Token::LParen, "Expected '(' at start of parameter list") {
            while !self.check(Token::RParen) && self.current_token.is_some() {
                let param = self.mark();
                self.parse_identifier();
                if self.expect(Token::Colon, "Expected ':' after parameter name")
                    && self.parse_type_expr() != K::Error
                {
                    self.complete(param, K::Parameter);
                } else {
                    self.synchronize_until(&[
                        Token::Comma,
                        Token::RParen,
                        Token::LBrace,
                        Token::Arrow,
                        Token::KwWhere,
                    ]);
                    self.complete(param, K::Error);
                }
                if !self.eat(Token::Comma) {
                    break;
                }
            }
            self.expect(Token::RParen, "Expected ')' at end of parameter list");
        }
        self.complete(list, K::Parameters);
    }

    // Only a '[' immediately after 'let' starts a shape pattern. A type
    // splice and a pattern rest have the same spelling but different roles.
    fn parse_shape_pattern(&mut self) {
        let pattern = self.mark();
        self.advance();
        while self.current_token.is_some() && !self.check(Token::RBracket) {
            let slot = self.mark();
            let rest = self.eat(Token::DoubleDot);
            let mut kind = if !self.check(Token::Identifier) || (rest && self.text() == "_") {
                self.report_error(if rest {
                    "Expected a rest name after '..'"
                } else {
                    "Expected a name, '_' or '..name' in shape pattern"
                });
                K::Error
            } else if rest {
                self.parse_identifier();
                K::Rest
            } else {
                let hole = self.text() == "_";
                self.advance();
                if hole { K::Hole } else { K::Name }
            };
            if kind != K::Error
                && !matches!(
                    self.current_token,
                    None | Some(Token::Comma | Token::RBracket | Token::Assign | Token::SemiColon)
                )
            {
                self.report_error("Expected ',' or ']' after shape pattern slot");
                kind = K::Error;
            }
            if kind == K::Error {
                self.synchronize_until(&[Token::Comma, Token::RBracket, Token::Assign]);
            }
            self.complete(slot, kind);
            if !self.eat(Token::Comma) {
                break;
            }
        }
        self.expect(Token::RBracket, "Expected ']' after shape pattern");
        self.complete(pattern, K::ShapePattern);
    }

    fn parse_stmt(&mut self, in_block: bool) {
        let statement = self.mark();
        let attrs = self.parse_attributes();
        // An attributed leading block owns its attributes, including when the
        // Pratt loop subsequently turns it into a larger expression.
        let starts_block = self.check(Token::LBrace);
        let inner = if starts_block { statement } else { self.mark() };
        let mut terminator = None;
        let mut optional_semi = false;
        let mut kind = match self.current_token {
            Some(Token::KwFunc) => {
                self.advance();
                self.parse_func_proto();
                if self.check(Token::SemiColon) {
                    optional_semi = true;
                } else {
                    self.parse_block();
                }
                K::Function
            }
            Some(Token::KwStruct) => {
                self.parse_struct();
                K::Struct
            }
            Some(Token::KwEnv) => {
                if in_block {
                    self.report_error("Environment declarations are only allowed at file scope");
                }
                self.parse_env_decl();
                K::Environment
            }
            Some(Token::KwIf) => {
                self.parse_if();
                K::If
            }
            Some(Token::KwFor) => {
                self.parse_for();
                K::For
            }
            Some(Token::KwLet) => {
                terminator = Some("Expected ';' at end of let statement");
                self.advance();
                if self.check(Token::LBracket) {
                    self.parse_shape_pattern();
                    if self.expect(Token::Assign, "Expected '=' after shape pattern") {
                        self.parse_expr();
                    } else {
                        self.complete(self.mark(), K::Error);
                    }
                } else {
                    self.parse_identifier();
                    if self.eat(Token::Colon) {
                        self.parse_type_expr();
                    }
                    if self.eat(Token::Assign) {
                        self.parse_expr();
                    }
                }
                K::Let
            }
            Some(Token::KwBreak) => {
                self.advance();
                terminator = Some("Expected ';' at end of break statement");
                K::Break
            }
            Some(Token::KwContinue) => {
                self.advance();
                terminator = Some("Expected ';' at end of continue statement");
                K::Continue
            }
            Some(Token::KwReturn) => {
                self.advance();
                terminator = Some("Expected ';' at end of return statement");
                if !self.check(Token::SemiColon) {
                    self.parse_expr();
                }
                K::Return
            }
            Some(Token::Identifier)
                if self.text() == "import" && self.peek() == Some(Token::Identifier) =>
            {
                self.report_error("Import statements are no longer supported");
                self.synchronize_until(&[]);
                optional_semi = true;
                K::Error
            }
            Some(Token::DoubleDot) if in_block => {
                self.report_error("Environment spreads require a named environment");
                self.synchronize_until(&[]);
                optional_semi = true;
                K::Error
            }
            None | Some(Token::SemiColon | Token::RBrace) if attrs.any => {
                self.report_error("Expected a target after attribute");
                optional_semi = true;
                K::Error
            }
            _ => {
                let form = if starts_block {
                    self.parse_block_operand(statement)
                } else {
                    self.parse_expr()
                };
                let standalone_block = starts_block && form == Form::Block;
                let is_tail = if in_block {
                    self.check(Token::RBrace) && (!attrs.any || starts_block)
                } else {
                    self.current_token.is_none() && !attrs.any && !standalone_block
                };
                if self.eat(Token::Assign) {
                    self.parse_expr();
                    terminator = Some("Expected ';' at end of assignment");
                    K::Assignment
                } else if is_tail {
                    self.complete(statement, K::Tail);
                    return;
                } else {
                    if standalone_block {
                        optional_semi = true;
                    } else {
                        terminator = Some("Expected ';' at end of expression statement");
                    }
                    K::ExprStmt
                }
            }
        };
        if let Some(message) = terminator
            && !self.check(Token::SemiColon)
        {
            self.report_error(message);
            self.synchronize_until(&[
                Token::Comma,
                Token::KwIf,
                Token::KwFor,
                Token::KwReturn,
                Token::KwBreak,
                Token::KwContinue,
                Token::KwElse,
                Token::LBrace,
            ]);
            kind = K::Error;
        }
        self.complete(inner, kind);
        if terminator.is_some() || optional_semi {
            self.eat(Token::SemiColon);
        }
        self.complete(statement, K::Statement);
    }

    fn parse_for(&mut self) {
        self.advance();
        self.parse_identifier();
        self.expect(Token::KwIn, "Expected 'in' after for variable");
        let range = self.mark();
        self.parse_expr();
        self.expect(Token::DoubleDot, "Expected '..' in for range");
        self.parse_range_after_dots(range);
        self.parse_block();
    }

    fn parse_if(&mut self) {
        self.advance();
        self.parse_expr();
        self.parse_block();
        if self.eat(Token::KwElse) {
            if self.check(Token::KwIf) {
                let branch = self.mark();
                self.parse_if();
                self.complete(branch, K::If);
            } else {
                self.parse_block();
            }
        }
    }

    fn has_block_closer(&self) -> bool {
        let mut depth = 0;
        for token in self.ahead() {
            match token {
                Token::LBrace => depth += 1,
                Token::RBrace if depth == 0 => return true,
                Token::RBrace => depth -= 1,
                _ => {}
            }
        }
        false
    }

    fn parse_block(&mut self) {
        self.parse_block_with_attributes(self.mark());
    }

    fn parse_block_with_attributes(&mut self, block: Mark) {
        let body = self.mark();
        let mut has_closer = None;
        if self.expect(Token::LBrace, "Expected '{' at beginning of block") {
            while !matches!(
                self.current_token,
                None | Some(
                    Token::RBrace
                        | Token::RBracket
                        | Token::RParen
                        | Token::Pipe
                        | Token::Comma
                        | Token::KwElse
                )
            ) {
                if self.eat(Token::SemiColon) {
                    continue;
                }
                // Preserve following declarations when a closer is missing.
                if matches!(
                    self.current_token,
                    Some(Token::KwFunc | Token::KwStruct | Token::KwEnv | Token::At)
                ) && !*has_closer.get_or_insert_with(|| self.has_block_closer())
                {
                    break;
                }
                let before = self.cursor;
                self.parse_stmt(true);
                if self.cursor == before {
                    break;
                }
            }
            self.expect(Token::RBrace, "Expected '}' at end of block");
        }
        self.complete(body, K::Body);
        self.complete(block, K::Block);
    }

    fn parse_func_proto(&mut self) {
        let proto = self.mark();
        self.parse_identifier();
        if self.check(Token::Lt) {
            self.parse_generic_param_list();
        }
        self.parse_param_list();
        if self.eat(Token::Arrow) {
            self.parse_type_expr();
        }
        if self.check(Token::KwWhere) {
            self.parse_where_clause();
        }
        self.complete(proto, K::Prototype);
    }

    fn parse_struct(&mut self) {
        self.advance();
        self.parse_identifier();
        if self.check(Token::Lt) {
            self.parse_generic_param_list();
        }
        let fields = self.mark();
        if self.expect(Token::LBrace, "Expected '{' at start of struct body") {
            while self.current_token.is_some() && !self.check(Token::RBrace) {
                let field = self.mark();
                self.parse_identifier();
                if self.expect(Token::Colon, "Expected ':' after field name") {
                    self.parse_type_expr();
                    self.complete(field, K::Field);
                    if self.check(Token::Identifier) {
                        // A comma between struct fields is optional.
                        continue;
                    }
                    if !self.check(Token::Comma)
                        && !self.check(Token::RBrace)
                        && self.current_token.is_some()
                    {
                        self.report_error("Expected a field, ',' or '}' after field type");
                    }
                } else {
                    self.complete(field, K::Error);
                }
                self.synchronize_until(&[Token::Comma, Token::RBrace]);
                if !self.eat(Token::Comma) {
                    break;
                }
            }
            self.expect(Token::RBrace, "Expected '}' at end of struct body");
        }
        self.complete(fields, K::Fields);
    }
}
