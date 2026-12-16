mod attributes;
mod types;

use crate::ast::*;
use crate::diagnostic::Severity;
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::Token;
use crate::name::Interner;
use crate::operators::{self, Prefix, Tail};
use logos::{Lexer, Logos};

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

pub struct Parser<'source> {
    lexer: Lexer<'source, Token>,
    interner: &'source mut Interner,
    current_token: Option<Token>,
    current_slice: &'source str,
    previous_end: usize,
    diagnostics: Vec<Diagnostic>,
}

impl<'source> Parser<'source> {
    pub fn new(source: &'source str, interner: &'source mut Interner) -> Self {
        let mut parser = Self {
            lexer: Token::lexer(source),
            interner,
            current_token: None,
            current_slice: "",
            previous_end: 0,
            diagnostics: Vec::new(),
        };
        parser.advance();
        parser
    }

    // --- Basic utilities ---

    fn peek(&self) -> Option<Token> {
        self.lexer.clone().next().and_then(|r| r.ok())
    }

    fn advance(&mut self) {
        if self.current_token.is_some() {
            self.previous_end = self.lexer.span().end;
        }
        loop {
            let token = self.lexer.next();
            self.current_slice = self.lexer.slice();
            match token {
                Some(Ok(token)) => {
                    self.current_token = Some(token);
                    break;
                }
                Some(Err(_)) => self.report_error("Invalid token"),
                None => {
                    self.current_token = None;
                    break;
                }
            }
        }
    }

    fn synchronize_until(&mut self, stops: &[Token]) {
        self.skip_nested_until(stops, &[Token::KwLet, Token::KwDim, Token::At, Token::Pipe]);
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

    fn take_semicolon(&mut self) -> Option<Span> {
        let span = self.lexer.span();
        self.eat(Token::SemiColon).then_some(span)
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
        let span = self.lexer.span();
        self.diagnostics
            .push(Diagnostic::error(Severity::Error, span, msg.to_string()));
    }

    pub fn parse(&mut self) -> CompileResult<Module> {
        let start = self.lexer.span().start;
        let file_env = self.at_file_header().then(|| self.parse_file_env());
        let mut stmts = Vec::new();
        while self.current_token.is_some() {
            if self.eat(Token::SemiColon) {
                continue;
            }
            if self.at_file_header() {
                self.report_error(if file_env.is_some() {
                    "Repeated file environment header"
                } else {
                    "File environment header must come first"
                });
                self.parse_file_env();
                continue;
            }
            let before = self.lexer.span().start;
            stmts.push(self.parse_stmt(false));
            // Only the file root may discard a stray closing delimiter.
            if self.lexer.span().start == before {
                self.advance();
            }
        }
        let module = Module {
            file_env,
            stmts,
            span: start..self.lexer.span().end,
        };
        CompileResult::with_diagnostics(module, std::mem::take(&mut self.diagnostics))
    }

    fn at_file_header(&self) -> bool {
        self.check(Token::At) && self.peek() == Some(Token::Bang)
    }

    // ident: TypeExpr
    fn parse_param(&mut self) -> Result<Param, ()> {
        let start = self.lexer.span().start;
        let name = self.parse_identifier();
        if !self.expect(Token::Colon, "Expected ':' after parameter name") {
            return Err(());
        }
        let ty = self.parse_type_expr();
        if let TypeExpr::Error { .. } = ty {
            return Err(());
        }
        Ok(Param {
            name,
            ty,
            default_value: None,
            span: start..self.previous_end,
        })
    }

    fn parse_param_list(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        if !self.expect(Token::LParen, "Expected '(' at start of parameter list") {
            return params;
        }
        while !self.check(Token::RParen) && self.current_token.is_some() {
            match self.parse_param() {
                Ok(p) => {
                    params.push(p);
                }
                Err(_) => {
                    self.synchronize_until(&[
                        Token::Comma,
                        Token::RParen,
                        Token::LBrace,
                        Token::Arrow,
                    ]);
                }
            };
            if !self.eat(Token::Comma) {
                break;
            }
        }
        self.expect(Token::RParen, "Expected ')' at end of parameter list");
        params
    }

    fn parse_dim(&mut self) -> Vec<DimDecl> {
        self.advance(); // dim
        let mut decls = Vec::new();

        loop {
            let inner_start = self.lexer.span().start;
            let name = self.parse_identifier();

            let bound = self.eat(Token::Colon).then(|| self.parse_expr());
            let value = self.eat(Token::Assign).then(|| self.parse_expr());

            decls.push(DimDecl {
                name,
                bound,
                value,
                span: inner_start..self.previous_end.max(inner_start),
            });

            if !self.eat(Token::Comma) {
                break;
            }
        }

        decls
    }

    fn parse_stmt(&mut self, in_block: bool) -> Stmt {
        let start = self.lexer.span().start;
        let mut attributes = self.parse_attributes();
        let inner = self.lexer.span().start;
        let mut semicolon = None;
        let mut terminator = None;
        let stmt = match self.current_token {
            Some(Token::KwFunc) => {
                self.advance();
                let proto = self.parse_func_proto();
                semicolon = self.take_semicolon();
                let body = semicolon.is_none().then(|| self.parse_block());
                StmtImpl::Function(FuncDecl { proto, body })
            }
            Some(Token::KwStruct) => StmtImpl::Struct(self.parse_struct()),
            Some(Token::KwEnv) => {
                if in_block {
                    self.report_error("Environment declarations are only allowed at file scope");
                }
                StmtImpl::Env(self.parse_env_decl())
            }
            Some(Token::KwIf) => self.parse_if(),
            Some(Token::KwFor) => self.parse_for(),
            Some(Token::KwLet) => {
                terminator = Some("Expected ';' at end of let statement");
                StmtImpl::VarDecl(self.parse_var_decl())
            }
            Some(Token::KwDim) => {
                terminator = Some("Expected ';' after dim declaration");
                StmtImpl::DimDecl(self.parse_dim())
            }
            Some(Token::KwBreak) => {
                let span = self.lexer.span();
                self.advance();
                terminator = Some("Expected ';' at end of break statement");
                StmtImpl::Break(span)
            }
            Some(Token::KwContinue) => {
                let span = self.lexer.span();
                self.advance();
                terminator = Some("Expected ';' at end of continue statement");
                StmtImpl::Continue(span)
            }
            Some(Token::KwReturn) => {
                self.advance();
                terminator = Some("Expected ';' at end of return statement");
                StmtImpl::Return((!self.check(Token::SemiColon)).then(|| self.parse_expr()))
            }
            Some(Token::Identifier)
                if self.current_slice == "import" && self.peek() == Some(Token::Identifier) =>
            {
                self.report_error("Import statements are no longer supported");
                self.synchronize_until(&[]);
                semicolon = self.take_semicolon();
                StmtImpl::Error {
                    span: inner..self.previous_end,
                }
            }
            Some(Token::DoubleDot) if in_block => {
                self.report_error("Environment spreads require a named environment");
                self.synchronize_until(&[]);
                semicolon = self.take_semicolon();
                StmtImpl::Error {
                    span: inner..self.previous_end,
                }
            }
            None | Some(Token::SemiColon | Token::RBrace) if !attributes.is_empty() => {
                self.report_error("Expected a target after attribute");
                semicolon = self.take_semicolon();
                StmtImpl::Error {
                    span: start..self.previous_end,
                }
            }
            _ => {
                // Resolve target ownership before resuming the ordinary Pratt loop.
                let starts_block = self.check(Token::LBrace);
                let expr = if starts_block {
                    self.parse_block_operand(start, std::mem::take(&mut attributes))
                } else {
                    self.parse_expr()
                };
                if self.eat(Token::Assign) {
                    let value = self.parse_expr();
                    terminator = Some("Expected ';' at end of assignment");
                    StmtImpl::Assignment {
                        target: expr,
                        value,
                        span: inner..self.previous_end,
                    }
                } else {
                    let standalone = starts_block && matches!(expr, Expr::Block(_));
                    let tail = in_block && self.check(Token::RBrace) && attributes.is_empty();
                    if standalone || tail {
                        semicolon = self.take_semicolon();
                    } else {
                        terminator = Some("Expected ';' at end of expression statement");
                    }
                    StmtImpl::Expr(expr)
                }
            }
        };
        if let Some(message) = terminator {
            semicolon = self.take_semicolon();
            if semicolon.is_none() {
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
                semicolon = self.take_semicolon();
                return Stmt {
                    attributes,
                    semicolon,
                    stmt: StmtImpl::Error {
                        span: start..self.previous_end.max(start),
                    },
                    span: start..self.previous_end.max(start),
                };
            }
        }
        Stmt {
            attributes,
            stmt,
            semicolon,
            span: start..self.previous_end.max(start),
        }
    }

    fn parse_var_decl(&mut self) -> VarDecl {
        let start = self.lexer.span().start;
        self.advance(); // let
        let name = self.parse_identifier();
        let ty = self.eat(Token::Colon).then(|| self.parse_type_expr());
        let init = self.eat(Token::Assign).then(|| self.parse_expr());
        VarDecl {
            name,
            ty,
            init,
            span: start..self.previous_end,
        }
    }

    fn parse_identifier(&mut self) -> Ident {
        let span = self.lexer.span();
        let id = if self.check(Token::Identifier) {
            let id = self.interner.get_or_intern(self.current_slice);
            self.advance();
            id
        } else {
            self.report_error(&format!(
                "Expected identifier, got {:?}",
                self.current_token
            ));
            self.interner.get_or_intern(ERROR_IDENT_NAME)
        };
        Ident { id, span }
    }

    fn parse_for(&mut self) -> StmtImpl {
        let start = self.lexer.span().start;
        self.advance(); // for
        let var = self.parse_identifier();
        self.expect(Token::KwIn, "Expected 'in' after for variable");
        let range_start = self.lexer.span().start;
        let first = self.parse_expr();
        self.expect(Token::DoubleDot, "Expected '..' in for range");
        let range = self.parse_range_after_dots(range_start, first);
        let body = self.parse_block();
        StmtImpl::For {
            var,
            range,
            body,
            span: start..self.previous_end,
        }
    }

    fn parse_if(&mut self) -> StmtImpl {
        self.advance(); // if
        let condition = self.parse_expr();
        let then_branch = self.parse_block();
        let else_branch = self.eat(Token::KwElse).then(|| {
            if self.check(Token::KwIf) {
                let start = self.lexer.span().start;
                ElseBranch::If(Box::new(Stmt {
                    attributes: Vec::new(),
                    stmt: self.parse_if(),
                    semicolon: None,
                    span: start..self.previous_end,
                }))
            } else {
                ElseBranch::Block(self.parse_block())
            }
        });
        StmtImpl::If {
            condtion: condition,
            then_branch,
            else_branch,
        }
    }

    fn has_block_closer(&self) -> bool {
        let mut depth = 0;
        for token in self.lexer.clone().flatten() {
            match token {
                Token::LBrace => depth += 1,
                Token::RBrace if depth == 0 => return true,
                Token::RBrace => depth -= 1,
                _ => {}
            }
        }
        false
    }

    fn parse_block(&mut self) -> Block {
        self.parse_block_with_attributes(self.lexer.span().start, Vec::new())
    }

    fn parse_block_with_attributes(&mut self, start: usize, attributes: Vec<Attribute>) -> Block {
        let open = self.lexer.span().start;
        let mut stmts = Vec::new();
        let mut tail = None;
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
                // Declarations are legal in blocks. If the block is unclosed,
                // leave a following declaration (and its attributes) at file scope.
                if matches!(
                    self.current_token,
                    Some(Token::KwFunc | Token::KwStruct | Token::KwEnv | Token::At)
                ) && !*has_closer.get_or_insert_with(|| self.has_block_closer())
                {
                    break;
                }
                let before = self.lexer.span().start;
                let stmt = self.parse_stmt(true);
                if self.check(Token::RBrace)
                    && stmt.semicolon.is_none()
                    && let StmtImpl::Expr(expr) = stmt.stmt
                {
                    tail = Some(Box::new(BlockTail {
                        expr,
                        span: stmt.span,
                    }));
                    break;
                }
                stmts.push(stmt);
                if self.lexer.span().start == before {
                    break;
                }
            }
            self.expect(Token::RBrace, "Expected '}' at end of block");
        }
        let end = self.previous_end.max(open);
        Block {
            attributes,
            stmts,
            tail,
            braces: open..end,
            span: start..end,
        }
    }

    // func name[<generic_list>](params) [-> ReturnType]
    fn parse_func_proto(&mut self) -> FuncProto {
        let start = self.lexer.span().start;
        let name = self.parse_identifier();
        let generics = if self.check(Token::Lt) {
            self.parse_generic_param_list()
        } else {
            Vec::new()
        };
        let params = self.parse_param_list();
        let return_type = if self.check(Token::Arrow) {
            self.advance();
            Some(self.parse_type_expr())
        } else {
            None
        };

        FuncProto {
            name,
            generics,
            params,
            return_type,
            span: start..self.previous_end.max(start),
        }
    }

    fn parse_struct(&mut self) -> StructDecl {
        self.advance(); // struct
        let name = self.parse_identifier();
        let generics = if self.check(Token::Lt) {
            self.parse_generic_param_list()
        } else {
            Vec::new()
        };

        let mut fields = Vec::new();
        if self.expect(Token::LBrace, "Expected '{' at start of struct body") {
            while self.current_token.is_some() && !self.check(Token::RBrace) {
                let start = self.lexer.span().start;
                let name = self.parse_identifier();
                if self.expect(Token::Colon, "Expected ':' after field name") {
                    let ty = self.parse_type_expr();
                    fields.push(FieldDecl {
                        name,
                        ty,
                        span: start..self.previous_end.max(start),
                    });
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
                }
                self.synchronize_until(&[Token::Comma, Token::RBrace]);
                if !self.eat(Token::Comma) {
                    break;
                }
            }
            self.expect(Token::RBrace, "Expected '}' at end of struct body");
        }
        StructDecl {
            name,
            generics,
            fields,
        }
    }

    fn parse_numeric_literal(&mut self) -> Expr {
        let literal = match self.current_token {
            Some(Token::IntegerLiteral) => self.current_slice.parse::<i64>().ok().map(Literal::Int),
            Some(Token::FloatLiteral) => self
                .current_slice
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .map(Literal::Float),
            _ => unreachable!("numeric literal parser requires a numeric token"),
        };
        let expr = match literal {
            Some(literal) => Expr::Literal(literal),
            None => {
                self.report_error("Numeric literal is out of range");
                Expr::Error(self.lexer.span())
            }
        };
        self.advance();
        expr
    }

    fn parse_expr(&mut self) -> Expr {
        self.parse_expr_bp(0)
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Expr {
        self.try_parse_expr_bp(min_bp).unwrap_or_else(|| {
            self.report_error(&format!(
                "Unexpected token in expression: {:?}",
                self.current_token
            ));
            let span = self.lexer.span();
            Expr::Error(span)
        })
    }

    // Leave a missing operand's delimiter for the caller to diagnose and consume.
    fn try_parse_expr_bp(&mut self, min_bp: u8) -> Option<Expr> {
        let start = self.lexer.span().start;
        let left = self.parse_operand()?;
        Some(self.parse_continuations(start, left, min_bp))
    }

    fn parse_block_operand(&mut self, start: usize, attributes: Vec<Attribute>) -> Expr {
        let block = self.parse_block_with_attributes(start, attributes);
        self.parse_continuations(start, Expr::Block(Box::new(block)), 0)
    }

    fn parse_continuations(&mut self, start: usize, mut left: Expr, min_bp: u8) -> Expr {
        while let Some((left_bp, action)) = self.current_token.as_ref().and_then(operators::tail) {
            if left_bp < min_bp {
                break;
            }
            self.advance();
            left = match action {
                Tail::Binary { op, right_bp } => Expr::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(self.parse_expr_bp(right_bp)),
                },
                Tail::Conditional { right_bp } => {
                    // A conditional inside the guard requires parentheses.
                    self.parse_conditional_after_if(start, left, left_bp + 1, right_bp)
                }
                Tail::Member => Expr::MemberAccess {
                    target: Box::new(left),
                    member: self.parse_identifier(),
                },
                Tail::Index => self.parse_index_after_open(left),
                Tail::Call => self.parse_call_after_open(left, Vec::new()),
                Tail::Qualified => {
                    if self.check(Token::Lt) {
                        let generics = self.parse_generic_argument_list();
                        if !self.expect(Token::LParen, "Expected '(' after generic arguments") {
                            return Expr::Error(self.lexer.span());
                        }
                        self.parse_call_after_open(left, generics)
                    } else {
                        Expr::NamespaceAccess {
                            namespace: Box::new(left),
                            member: self.parse_identifier(),
                        }
                    }
                }
            };
        }
        left
    }

    fn parse_conditional_after_if(
        &mut self,
        start: usize,
        then_value: Expr,
        condition_bp: u8,
        else_bp: u8,
    ) -> Expr {
        let condition = self.try_parse_expr_bp(condition_bp).unwrap_or_else(|| {
            self.report_error("Expected condition after 'if' in conditional expression");
            Expr::Error(self.lexer.span())
        });
        let else_value = if self.expect(Token::KwElse, "Expected 'else' in conditional expression")
        {
            self.try_parse_expr_bp(else_bp).unwrap_or_else(|| {
                self.report_error("Expected expression after 'else'");
                Expr::Error(self.lexer.span())
            })
        } else {
            Expr::Error(self.lexer.span())
        };
        Expr::Conditional(Box::new(ConditionalExpr {
            then_value,
            condition,
            else_value,
            span: start..self.previous_end,
        }))
    }

    fn parse_call_after_open(&mut self, func: Expr, generics: Vec<TypeExpr>) -> Expr {
        Expr::Call {
            func: Box::new(func),
            generics,
            args: self.parse_arguments_after_open(),
        }
    }

    fn parse_operand(&mut self) -> Option<Expr> {
        if let Some((op, right_bp)) = self.current_token.as_ref().and_then(operators::prefix) {
            self.advance();
            return Some(match op {
                Prefix::Negate => self.parse_negation(right_bp),
            });
        }

        Some(match self.current_token {
            Some(Token::IntegerLiteral | Token::FloatLiteral) => self.parse_numeric_literal(),
            Some(Token::KwTrue | Token::KwFalse) => {
                let value = self.check(Token::KwTrue);
                self.advance();
                Expr::Literal(Literal::Bool(value))
            }
            Some(Token::Identifier) => Expr::Variable(self.parse_identifier()),
            Some(Token::StringLiteral) => {
                let val = self.current_slice.to_string();
                self.advance();
                Expr::Literal(Literal::String(val))
            }
            Some(Token::LBrace) => Expr::Block(Box::new(self.parse_block())),
            Some(Token::At) => {
                let start = self.lexer.span().start;
                let attributes = self.parse_attributes();
                if !self.check(Token::LBrace) {
                    self.report_error("Expected a block after attribute in expression");
                    return Some(Expr::Error(start..self.previous_end));
                }
                Expr::Block(Box::new(
                    self.parse_block_with_attributes(start, attributes),
                ))
            }
            Some(Token::KwEnv) => {
                let span = self.lexer.span();
                self.report_error("Environment declarations are not value expressions");
                if self.peek() == Some(Token::LBrace) {
                    self.advance();
                    self.synchronize_until(&[Token::Comma]);
                }
                Expr::Error(span)
            }
            Some(Token::LBracket) => self.parse_array_literal(),
            Some(Token::LParen) => self.parse_parenthesized_expr(),
            _ => return None,
        })
    }

    fn parse_negation(&mut self, right_bp: u8) -> Expr {
        // The magnitude of i64::MIN cannot be parsed as a positive i64.
        if self.check(Token::IntegerLiteral) && self.current_slice == "9223372036854775808" {
            self.advance();
            return Expr::Literal(Literal::Int(i64::MIN));
        }
        match self.parse_expr_bp(right_bp) {
            Expr::Literal(Literal::Int(value)) if value != i64::MIN => {
                Expr::Literal(Literal::Int(-value))
            }
            Expr::Literal(Literal::Float(value)) => Expr::Literal(Literal::Float(-value)),
            operand => Expr::Negate(Box::new(operand)),
        }
    }

    fn parse_parenthesized_expr(&mut self) -> Expr {
        let open = self.lexer.span().start;
        self.advance();
        if self.eat(Token::RParen) {
            return Expr::Unit(open..self.previous_end);
        }
        let start = self.lexer.span().start;
        let expr = if self.check(Token::Comma) {
            self.report_error("Expected first tuple element before ','");
            Expr::Error(self.lexer.span())
        } else {
            self.parse_expr()
        };
        let expr = if self.check(Token::Pipe) {
            Expr::Generator(Box::new(self.parse_qualified(expr, start, Token::RParen)))
        } else if self.check(Token::Comma) {
            let mut items = vec![expr];
            while self.check(Token::Comma) {
                self.advance();
                if self.check(Token::RParen) {
                    break;
                }
                items.push(self.parse_expr());
            }
            Expr::Tuple(items)
        } else {
            expr
        };
        self.expect(Token::RParen, "Expected ')' after expression");
        expr
    }

    // Convert only names and tuples of names into binding patterns.
    fn binding_pattern(expr: Expr) -> Option<Pattern> {
        match expr {
            Expr::Variable(name) => Some(Pattern::Name(name)),
            Expr::Tuple(items) => items
                .into_iter()
                .map(Self::binding_pattern)
                .collect::<Option<Vec<_>>>()
                .map(Pattern::Tuple),
            _ => None,
        }
    }

    // Ranges are accepted as generator sources without changing ordinary
    // expression precedence or the existing for-loop grammar.
    fn parse_generator_source(&mut self) -> Expr {
        let start = self.lexer.span().start;
        let first = self.parse_expr();
        if !self.check(Token::DoubleDot) {
            return first;
        }
        self.advance();
        Expr::Range(Box::new(self.parse_range_after_dots(start, first)))
    }

    fn parse_range_after_dots(&mut self, start: usize, first: Expr) -> Range {
        let end = self.parse_expr();
        let step = self.eat(Token::KwStep).then(|| self.parse_expr());
        Range {
            start: first,
            end,
            step,
            span: start..self.previous_end.max(start),
        }
    }

    fn parse_qualified(&mut self, body: Expr, start: usize, close: Token) -> QualifiedExpr {
        self.expect(Token::Pipe, "Expected '|' before qualifiers");
        let mut qualifiers = Vec::new();
        let mut has_generator = false;
        while self.current_token.is_some() && !self.check(close.clone()) {
            let begin = self.lexer.span().start;
            let is_let = self.check(Token::KwLet);
            if is_let {
                self.advance();
            }
            let head = self.parse_expr();
            let qualifier = if is_let || self.check(Token::KwIn) {
                let pattern = Self::binding_pattern(head);
                let value = if is_let {
                    self.expect(Token::Assign, "Expected '=' in qualifier binding");
                    self.parse_expr()
                } else {
                    self.advance();
                    has_generator = true;
                    self.parse_generator_source()
                };
                match pattern {
                    Some(pattern) if is_let => Qualifier::Let { pattern, value },
                    Some(pattern) => Qualifier::Bind {
                        pattern,
                        source: value,
                    },
                    None => {
                        self.report_error("Expected name or tuple of names in qualifier binding");
                        Qualifier::Error(begin..self.previous_end.max(begin))
                    }
                }
            } else {
                Qualifier::Filter(head)
            };
            qualifiers.push(qualifier);
            if !self.eat(Token::Comma) {
                break;
            }
        }
        if !has_generator {
            self.report_error("A qualified expression requires at least one generator");
        }
        QualifiedExpr {
            body,
            qualifiers,
            span: start..self.previous_end.max(start),
        }
    }

    // Preserve existing comma/whitespace-separated vector literals.
    fn parse_array_literal(&mut self) -> Expr {
        let start = self.lexer.span().start;
        self.expect(Token::LBracket, "Expected '[' at start of array literal");
        let mut rows = vec![Vec::new()];
        while !self.check(Token::RBracket) && self.current_token.is_some() {
            if self.check(Token::SemiColon) {
                self.advance();
                rows.push(Vec::new());
                continue;
            }
            let before = self.lexer.span().start;
            let expr = self.parse_expr();
            if self.lexer.span().start == before {
                break;
            }
            if self.check(Token::Pipe) {
                if rows.len() != 1 || !rows[0].is_empty() {
                    self.report_error("A comprehension must have exactly one body expression");
                }
                let qualified = self.parse_qualified(expr, start, Token::RBracket);
                self.expect(Token::RBracket, "Expected ']' after comprehension");
                return Expr::Comprehension(Box::new(qualified));
            }
            rows.last_mut().unwrap().push(expr);
            if self.check(Token::Comma) {
                self.advance();
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of array literal");
        Expr::TensorLiteral {
            rows,
            span: start..self.previous_end,
        }
    }

    fn parse_index_after_open(&mut self, target: Expr) -> Expr {
        // Leave enclosing delimiters to their caller when ']' is missing.
        const BOUNDARIES: &[Token] = &[
            Token::Comma,
            Token::RBracket,
            Token::RParen,
            Token::RBrace,
            Token::SemiColon,
            Token::Pipe,
        ];
        let mut indices = Vec::new();
        while !self.check(Token::RBracket) && self.current_token.is_some() {
            indices.push(self.parse_expr());
            if let Some(token) = &self.current_token
                && !BOUNDARIES.contains(token)
            {
                self.report_error("Expected ',' or ']' after index expression");
                self.synchronize_until(BOUNDARIES);
            }
            if !self.check(Token::Comma) {
                break;
            }
            self.advance();
        }
        self.expect(Token::RBracket, "Expected ']' at end of index access");
        Expr::Index {
            target: Box::new(target),
            indices,
        }
    }
}
