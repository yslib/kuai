use crate::ast::*;
use crate::diagnostic::Severity;
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::lexer::Token;
use crate::name::Interner;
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

    /// skip tokens until a reasonable point to continue parsing
    fn synchronize(&mut self) {
        // Simple synchronization: skip to the next semicolon or end of a block.
        while let Some(token) = &self.current_token {
            match token {
                Token::SemiColon | Token::RBrace => {
                    // Found a synchronization point.
                    self.advance();
                    break;
                }
                Token::KwFunc | Token::KwStruct | Token::KwImport => return,
                _ => self.advance(),
            }
        }
    }

    fn synchronize_until(&mut self, stop_tokens: &[Token]) {
        while let Some(token) = &self.current_token {
            if stop_tokens.contains(token) {
                break;
            }
            self.advance();
        }
    }

    fn check(&self, token: Token) -> bool {
        self.current_token == Some(token)
    }

    fn expect(&mut self, token: Token, msg: &str) -> bool {
        if self.check(token) {
            self.advance();
            true
        } else {
            self.report_error(msg);
            false
        }
    }

    fn report_error(&mut self, msg: &str) {
        let span = self.lexer.span();
        self.diagnostics
            .push(Diagnostic::error(Severity::Error, span, msg.to_string()));
        // Remove panic - let parser continue collecting errors
    }

    pub fn parse(&mut self) -> CompileResult<Module> {
        let start = self.lexer.span().start;
        let attributes = self.parse_top_level_attributes();
        let stmts = self.parse_impl();
        let end = self.lexer.span().end;

        let module = Module {
            top_level_attributes: attributes,
            stmts,
            span: start..end,
        };

        CompileResult::with_diagnostics(module, self.diagnostics.clone())
    }

    fn parse_top_level_attributes(&mut self) -> Vec<Attribute> {
        //TODO:: ignore top-level attributes for now, becuase they are not used in current design
        // and it's a bit complex to handle them correctly.
        // for example, @kernel should be attached to func decl, not module.
        // A: only those attributes with semi-colon can be treated as module-level attributes.
        // B: top-level attributes with # prefix are module-level attributes.
        // They're not determined yet.
        Vec::new()
    }

    pub fn parse_impl(&mut self) -> Vec<Stmt> {
        let mut stmts = Vec::new();
        while self.current_token.is_some() {
            // Skip empty statements (bare semicolons)
            if self.check(Token::SemiColon) {
                self.advance();
                continue;
            }
            stmts.push(self.parse_stmt());
        }
        stmts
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
                    self.synchronize_until(&[Token::Comma, Token::RParen]);
                }
            };
            if self.check(Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(Token::RParen, "Expected ')' at end of parameter list");
        params
    }

    // AttributeArg = [ Identifier, "=" ], ( Literal | Identifier ) ;
    fn parse_argument(&mut self) -> Result<Argument, ()> {
        if let Some(Token::Identifier) = self.current_token {
            if let Some(Token::Assign) = self.peek() {
                // Named argument
                let name = self.parse_identifier();
                if !self.expect(Token::Assign, "Expected '=' in named argument") {
                    return Err(());
                }
                if self.check(Token::Attribute) {
                    let attr = self.parse_attribute();
                    return Ok(Argument::Attribute(attr));
                }
                let value = self.parse_expr(0);
                return Ok(Argument::Named { name, value });
            }
        }

        if self.check(Token::Attribute) {
            let attr = self.parse_attribute();
            return Ok(Argument::Attribute(attr));
        }
        let expr = self.parse_expr(0);
        if let Expr::Error { .. } = expr {
            return Err(());
        }
        Ok(Argument::Positional(expr))
    }

    //
    fn parse_argument_list(&mut self) -> Vec<Argument> {
        let mut args = Vec::new();
        if !self.expect(Token::LParen, "Expected '(' at begin of argument list") {
            return args;
        }
        while !self.check(Token::RParen) && self.current_token.is_some() {
            let start = self.lexer.span().start;
            match self.parse_argument() {
                Ok(Argument::Positional(body)) if self.check(Token::Pipe) => {
                    if !args.is_empty() {
                        self.report_error(
                            "A generator mixed with other arguments must be parenthesized",
                        );
                    }
                    args.push(Argument::Positional(Expr::Generator(Box::new(
                        self.parse_qualified(body, start, Token::RParen),
                    ))));
                    break;
                }
                Ok(a) => args.push(a),
                Err(_) => {
                    self.synchronize_until(&[Token::Comma, Token::RParen]);
                }
            };
            if self.check(Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(Token::RParen, "Expected ')' at end of argument list");
        args
    }

    fn parse_attribute(&mut self) -> Attribute {
        let start = self.lexer.span().start;
        if !self.check(Token::Attribute) {
            self.report_error("Expected attribute");
            return Attribute {
                name: ERROR_IDENT_NAME.to_string(),
                args: Vec::new(),
                span: self.lexer.span(),
            };
        }
        let name = self.current_slice[1..].to_string();
        self.advance();
        let args = if self.check(Token::LParen) {
            self.parse_argument_list()
        } else {
            Vec::new()
        };
        Attribute {
            name,
            args,
            span: start..self.previous_end,
        }
    }

    // --- Attribute parser (the foundation for extensibility) ---
    //
    //Attribute = AttrTag, [ "(", ArgList, ")" ] ;

    // (* Attribute argument lists accept either key=value pairs or bare values. *)
    // ArgList   = AttributeArg, { ",", AttributeArg } ;
    // AttributeArg = [ Identifier, "=" ], ( Literal | Identifier ) ;

    // High-level parsing logic: parse all attributes before the declaration itself.
    fn parse_with_attributes<F, T>(&mut self, parse_fn: F) -> T
    where
        F: Fn(&mut Self, Vec<Attribute>) -> T,
    {
        let mut attributes = Vec::new();

        // Keep parsing attributes while the next token starts with @.
        while self.check(Token::Attribute) {
            let attr = self.parse_attribute();
            attributes.push(attr);
        }
        parse_fn(self, attributes)
    }

    fn parse_dim(&mut self) -> Vec<DimDecl> {
        // 'dim' DimName [':' TypeExpr ] [ '=' Expr ] ;
        if !self.expect(Token::KwDim, "Expected 'dim'") {
            self.report_error("Expected 'dim' keyword");
            self.synchronize();
            return Vec::new();
        }

        let mut decls = Vec::new();

        loop {
            let inner_start = self.lexer.span().start;
            let name = self.parse_identifier();

            let mut bound = None;
            let mut value = None;

            // parse bound
            if self.check(Token::Colon) {
                self.advance();
                bound = Some(self.parse_expr(0));
            }

            // assign value
            if self.check(Token::Assign) {
                self.advance();
                value = Some(self.parse_expr(0));
            }

            decls.push(DimDecl {
                name,
                bound,
                value,
                span: inner_start..self.lexer.span().end,
            });

            if self.check(Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        self.expect(Token::SemiColon, "Expected ';' after dim declaration");
        decls
    }

    fn parse_stmt(&mut self) -> Stmt {
        let start = self.lexer.span().start;
        self.parse_with_attributes(|p, attrs| {
            match p.current_token {
                Some(Token::KwFunc) => p.parse_func(attrs),
                Some(Token::KwStruct) => p.parse_struct(attrs),
                Some(Token::KwImport) => p.parse_import(),
                Some(Token::KwDim) => {
                    let stmt = StmtImpl::DimDecl(p.parse_dim());
                    Stmt {
                        attributes: attrs,
                        stmt,
                        span: start..p.previous_end,
                    }
                }
                Some(Token::KwLet) => {
                    // 'let' var_name [: TypeExpr ] [= Expr ];
                    p.advance();
                    let name = p.parse_identifier();
                    let ty = if p.check(Token::Colon) {
                        p.advance();
                        Some(p.parse_type_expr())
                    } else {
                        None
                    };
                    let init = if p.check(Token::Assign) {
                        p.advance();
                        Some(p.parse_expr(0))
                    } else {
                        None
                    };
                    if !p.expect(Token::SemiColon, "Expected ';' at end of let statement") {
                        p.synchronize();
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::Error {
                                span: p.lexer.span(),
                            },
                        }
                    } else {
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::VarDecl(VarDecl {
                                name,
                                ty,
                                init,
                                span: p.lexer.span(),
                            }),
                        }
                    }
                }
                Some(Token::KwBreak) => {
                    let span = p.lexer.span();
                    p.advance();
                    let stmt = StmtImpl::Break(span);
                    if !p.expect(Token::SemiColon, "Expected ';' at end of break statement") {
                        p.synchronize();
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::Error {
                                span: p.lexer.span(),
                            },
                        }
                    } else {
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt,
                        }
                    }
                }
                Some(Token::KwContinue) => {
                    let span = p.lexer.span();
                    p.advance();
                    let stmt = StmtImpl::Continue(span);
                    if !p.expect(
                        Token::SemiColon,
                        "Expected ';' at end of continue statement",
                    ) {
                        p.synchronize();
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::Error {
                                span: p.lexer.span(),
                            },
                        }
                    } else {
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt,
                        }
                    }
                }
                Some(Token::KwFor) => p.parse_for(attrs),
                Some(Token::KwIf) => p.parse_if(attrs),
                Some(Token::KwReturn) => {
                    p.advance();
                    let expr = p.parse_expr(0); // 0 is the lowest precedence.
                    if !p.expect(Token::SemiColon, "Expected ';' at end of return statement") {
                        p.synchronize();
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::Error {
                                span: p.lexer.span(),
                            },
                        }
                    } else {
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::Return(expr),
                        }
                    }
                }
                _ => {
                    let expr = p.parse_expr(0);
                    let stmt_impl = if p.check(Token::Assign) {
                        p.advance();
                        let value = p.parse_expr(0);
                        StmtImpl::Assignment {
                            target: expr,
                            value,
                            span: p.lexer.span(),
                        }
                    } else {
                        StmtImpl::Expr(expr)
                    };
                    if !p.expect(
                        Token::SemiColon,
                        "Expected ';' at end of expression statement",
                    ) {
                        p.synchronize();
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: StmtImpl::Error {
                                span: p.lexer.span(),
                            },
                        }
                    } else {
                        Stmt {
                            span: start..p.previous_end,
                            attributes: attrs,
                            stmt: stmt_impl,
                        }
                    }
                }
            }
        })
    }

    fn parse_identifier(&mut self) -> Ident {
        if let Some(Token::Identifier) = self.current_token.clone() {
            let name = self.current_slice.to_string();
            let span = self.lexer.span();
            self.advance();
            let name = self.interner.get_or_intern(&name);
            Ident { id: name, span }
        } else {
            self.report_error(&format!(
                "Expected identifier, got {:?}",
                self.current_token
            ));
            let span = self.lexer.span();
            // Consume the unexpected token to avoid infinite loop
            self.advance();
            Ident {
                id: self.interner.get_or_intern(ERROR_IDENT_NAME), // TODO:: optimize this
                // later
                span,
            }
        }
    }
    fn parse_path(&mut self) -> Path {
        let start = self.lexer.span().start;
        let mut segments = Vec::new();
        loop {
            let ident = self.parse_identifier();
            segments.push(ident);
            if self.check(Token::DoubleColon) {
                self.advance(); // consume '::'
            } else {
                break;
            }
        }
        let end = self.lexer.span().end;
        Path {
            segments,
            span: start..end,
        }
    }

    fn parse_import(&mut self) -> Stmt {
        let start = self.lexer.span().start;
        if !self.expect(Token::KwImport, "Expected import") {
            return Stmt {
                span: start..self.previous_end,
                attributes: vec![],
                stmt: StmtImpl::Error {
                    span: self.lexer.span(),
                },
            };
        }
        let path = self.parse_path();
        let stmt = StmtImpl::Import(path);
        if !self.expect(Token::SemiColon, "Expected ';' at end of import statement") {
            self.synchronize();
            Stmt {
                span: start..self.previous_end,
                attributes: vec![],
                stmt: StmtImpl::Error {
                    span: self.lexer.span(),
                },
            }
        } else {
            Stmt {
                span: start..self.previous_end,
                attributes: vec![],
                stmt,
            }
        }
    }

    ///  GenericParam = Identifier, [ ":", TypeExpr ], [ "=", TypeExpr ] ;
    fn parse_generic_param(&mut self) -> GenericParam {
        let ident = self.parse_identifier();
        if !self.check(Token::Colon) && !self.check(Token::Assign) {
            return GenericParam {
                name: ident,
                bound: None,
                default_type: None,
                span: self.lexer.span(),
            };
        }
        match self.current_token {
            Some(Token::Colon) => {
                self.advance(); // consume ':'
                let bound = self.parse_type_expr();
                GenericParam {
                    name: ident,
                    bound: Some(bound),
                    default_type: None,
                    span: self.lexer.span(),
                }
            }
            Some(Token::Assign) => {
                self.advance(); // consume '='
                let default_type = self.parse_type_expr();
                GenericParam {
                    name: ident,
                    bound: None,
                    default_type: Some(default_type),
                    span: self.lexer.span(),
                }
            }
            _ => {
                self.report_error("Expected ':' or '=' in generic parameter");
                GenericParam {
                    name: ident,
                    bound: None,
                    default_type: None,
                    span: self.lexer.span(),
                }
            }
        }
    }

    fn parse_generic_param_list(&mut self) -> Vec<GenericParam> {
        let mut generics = Vec::new();
        if !self.expect(Token::Lt, "Expected '<' at start of generic parameters") {
            return generics;
        }
        while !self.check(Token::Gt) && self.current_token.is_some() {
            let generic = self.parse_generic_param();
            generics.push(generic);
            if self.check(Token::Comma) {
                self.advance(); // consume ','
            } else {
                break;
            }
        }
        self.expect(Token::Gt, "Expected '>' after generic parameters");
        generics
    }

    //  <f32, i32[N], ...>
    fn parse_generic_argument_list(&mut self) -> Vec<TypeExpr> {
        let mut args = Vec::new();
        if !self.expect(Token::Lt, "Expected '<' at start of generic arguments") {
            return args;
        }
        while !self.check(Token::Gt) && self.current_token.is_some() {
            match self.parse_type_expr() {
                TypeExpr::Error { .. } => {
                    self.synchronize_until(&[Token::Comma, Token::Gt]); // ,|>
                }
                ty => args.push(ty),
            }
            if self.check(Token::Comma) {
                self.advance(); // consume ','
            } else if !self.check(Token::Gt) {
                // Expected comma or closing >, break to avoid infinite loop
                break;
            }
        }
        self.expect(Token::Gt, "Expected '>' after generic arguments");
        args
    }

    // [dim1, dim2, ...]
    // Shape grammar is intentionally separate from general value expressions.
    fn parse_dim_expr(&mut self, min_bp: u8) -> DimExpr {
        let mut left = match self.current_token {
            Some(Token::IntegerLiteral) => {
                let span = self.lexer.span();
                let value = self.current_slice.parse::<i64>();
                self.advance();
                match value {
                    Ok(value) => DimExpr::Int(value),
                    Err(_) => {
                        self.report_error("Dimension literal is out of range");
                        DimExpr::Error(span)
                    }
                }
            }
            Some(Token::Identifier) => DimExpr::Name(self.parse_identifier()),
            Some(Token::LParen) => {
                self.advance();
                let value = self.parse_dim_expr(0);
                self.expect(Token::RParen, "Expected ')' after dimension expression");
                value
            }
            _ => {
                let span = self.lexer.span();
                self.report_error(
                    "Expected integer, dimension name or parenthesized dimension expression",
                );
                // The caller owns delimiters; leave them available for recovery.
                if !matches!(
                    self.current_token,
                    None | Some(Token::Comma | Token::RBracket | Token::RParen)
                ) {
                    self.advance();
                }
                return DimExpr::Error(span);
            }
        };

        loop {
            let (op, l_bp, r_bp) = match self.current_token {
                Some(Token::Plus) => (DimBinaryOp::Add, 1, 2),
                Some(Token::Minus) => (DimBinaryOp::Sub, 1, 2),
                Some(Token::Star) => (DimBinaryOp::Mul, 3, 4),
                Some(Token::Slash) => (DimBinaryOp::Div, 3, 4),
                _ => break,
            };
            if l_bp < min_bp {
                break;
            }
            self.advance();
            let right = self.parse_dim_expr(r_bp);
            left = DimExpr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        left
    }

    fn parse_shape_expr(&mut self) -> Vec<DimExpr> {
        let mut shape = Vec::new();
        if !self.expect(Token::LBracket, "Expected '[' at start of shape expression") {
            return shape;
        }
        while !self.check(Token::RBracket) && self.current_token.is_some() {
            shape.push(self.parse_dim_expr(0));
            if self.check(Token::Comma) {
                self.advance();
            } else if !self.check(Token::RBracket) {
                self.report_error("Expected ',' or ']' after dimension expression");
                self.synchronize_until(&[Token::Comma, Token::RBracket]);
                if self.check(Token::Comma) {
                    self.advance();
                }
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of shape expression");
        shape
    }

    // ShapeExpr := '[', TypeExpr+, ']'
    // GenericArgs := '<', TypeExpr+, '>'
    // UserDefinedType := Ident [GenericArgs]
    // TypeExpr := (UserDefinedType [ GenericArgs] [ ShapeExpr ]) | PrimitiveType [ ShapeExpr ]
    fn parse_type_expr(&mut self) -> TypeExpr {
        // base type  Primitive | Ident [<GenericArgs>]
        let mut ty = if let Some(token) = self.current_token.as_ref() {
            if let Some(prim_type) = PrimitiveType::from_token(token) {
                self.advance();
                TypeExpr::Primitive(prim_type)
            } else {
                match token {
                    Token::Identifier => {
                        // not turbo-fish style in decl context
                        let name = self.parse_identifier();
                        let generics = if self.check(Token::Lt) {
                            self.parse_generic_argument_list()
                        } else {
                            Vec::new()
                        };
                        TypeExpr::Named { name, generics }
                    }
                    _ => {
                        self.report_error("Expected type expression");
                        let span = self.lexer.span();
                        // Consume the unexpected token to avoid infinite loop
                        self.advance();
                        TypeExpr::Error { span }
                    }
                }
            }
        } else {
            self.report_error("Invalid token");
            TypeExpr::Error {
                span: self.lexer.span(),
            }
        };

        // parse shape if any like [f32, 128, 128]
        if self.check(Token::LBracket) {
            let shape = self.parse_shape_expr();
            ty = TypeExpr::Tensor {
                base: Box::new(ty),
                shape,
            };
        }
        ty
    }

    // 'for', var, 'in', ident .. ident [step expr] { ... }
    fn parse_for(&mut self, attributes: Vec<Attribute>) -> Stmt {
        let start = attributes
            .first()
            .map_or(self.lexer.span().start, |attribute| attribute.span.start);
        if !self.expect(Token::KwFor, "Expected 'for'") {
            self.synchronize();
        }
        let var = self.parse_identifier();
        if !self.expect(Token::KwIn, "Expected 'in' after for variable") {
            self.synchronize();
        }
        let range_start_span = self.lexer.span().start;
        let start_expr = self.parse_expr(0);
        if !self.expect(Token::DoubleDot, "Expected '..' in for range") {
            self.synchronize();
        }
        let end_expr = self.parse_expr(0);
        let range_end_span = self.lexer.span().end;
        let step_expr = if self.check(Token::KwStep) {
            self.advance();
            Some(self.parse_expr(0))
        } else {
            None
        };
        let body = self.parse_block();
        Stmt {
            span: start..self.previous_end,
            attributes,
            stmt: StmtImpl::For {
                var,
                range: Range {
                    start: start_expr,
                    end: end_expr,
                    step: step_expr,
                    span: range_start_span..range_end_span,
                },
                body,
                span: self.lexer.span(),
            },
        }
    }

    // 'if' condition block [ 'else' ( if | block ) ]
    fn parse_if(&mut self, attributes: Vec<Attribute>) -> Stmt {
        let start = attributes
            .first()
            .map_or(self.lexer.span().start, |attribute| attribute.span.start);
        if !self.expect(Token::KwIf, "Expected 'if'") {
            self.synchronize();
        }
        let condition = self.parse_expr(0);
        let then_branch = self.parse_block();
        let else_branch = if self.check(Token::KwElse) {
            self.advance();
            if self.check(Token::KwIf) {
                // else if
                Some(ElseBranch::If(Box::new(self.parse_if(Vec::new()))))
            } else {
                // else
                Some(ElseBranch::Block(self.parse_block()))
            }
        } else {
            None
        };
        Stmt {
            span: start..self.previous_end,
            attributes,
            stmt: StmtImpl::If {
                condtion: condition,
                then_branch,
                else_branch,
            },
        }
    }

    fn parse_block(&mut self) -> Block {
        let start = self.lexer.span().start;
        let mut stmts = Vec::new();
        if !self.expect(Token::LBrace, "Expected '{' at beginning of block") {
            self.synchronize();
            return Block {
                stmts,
                // Recovery may stop at the next declaration without consuming a token.
                span: start..self.previous_end.max(start),
            };
        }
        while !self.check(Token::RBrace) && self.current_token.is_some() {
            // Skip empty statements (bare semicolons)
            if self.check(Token::SemiColon) {
                self.advance();
                continue;
            }
            stmts.push(self.parse_stmt());
        }
        self.expect(Token::RBrace, "Expected '}' at end of block");
        Block {
            stmts,
            span: start..self.previous_end,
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

    //
    //(* Example: @kernel
    //         func forward(...) -> ... { ... } *)
    //FuncDecl= { Attribute }, "func", Identifier,["<", GenericParamList, ">"],
    //            "(", [ ParamList ], ")",
    //           [ "->", TypeExpr ],
    //          (Block | ";") ;
    //ParamList  = Param, { ",", Param } ;
    //Param      = Identifier, ":", TypeExpr ;

    fn parse_func(&mut self, attributes: Vec<Attribute>) -> Stmt {
        let start = attributes
            .first()
            .map_or(self.lexer.span().start, |attribute| attribute.span.start);
        if !self.expect(Token::KwFunc, "Expected func") {
            self.synchronize();
        }
        let proto = self.parse_func_proto();
        let body = if self.check(Token::SemiColon) {
            self.advance();
            None
        } else {
            Some(self.parse_block())
        };
        Stmt {
            span: start..self.previous_end,
            attributes,
            stmt: StmtImpl::Function(FuncDecl { proto, body }),
        }
    }

    // FieldDecl = Identifier, ":", TypeExpr ;
    fn parse_field_decl(&mut self) -> FieldDecl {
        let start = self.lexer.span().start;
        let name = self.parse_identifier();
        if !self.expect(Token::Colon, "Expected ':' after field name") {
            self.synchronize();
        }
        let ty = self.parse_type_expr();
        FieldDecl {
            name,
            ty,
            span: start..self.lexer.span().end,
        }
    }

    fn parse_field_list(&mut self) -> Vec<FieldDecl> {
        let mut fields = Vec::new();
        if !self.expect(Token::LBrace, "Expected '{' at start of struct body") {
            self.synchronize();
        }
        while !self.check(Token::RBrace) && self.current_token.is_some() {
            let field = self.parse_field_decl();
            fields.push(field);
            if self.check(Token::Comma) {
                self.advance();
            } else if !self.check(Token::RBrace) {
                // Expected comma or closing brace, synchronize to avoid infinite loop
                self.synchronize_until(&[Token::Comma, Token::RBrace]);
                if self.check(Token::Comma) {
                    self.advance();
                }
            }
        }
        self.expect(Token::RBrace, "Expected '}' at end of struct body");
        fields
    }

    // struct, Ident ['<', generics, '>' ] '{' FieldList '}'
    fn parse_struct(&mut self, attributes: Vec<Attribute>) -> Stmt {
        let start = attributes
            .first()
            .map_or(self.lexer.span().start, |attribute| attribute.span.start);
        if !self.expect(Token::KwStruct, "Expected struct") {
            self.synchronize();
        }
        let name = self.parse_identifier();
        let generics = if self.check(Token::Lt) {
            self.parse_generic_param_list()
        } else {
            Vec::new()
        };
        let fields = self.parse_field_list();
        Stmt {
            span: start..self.previous_end,
            attributes,
            stmt: StmtImpl::Struct(StructDecl {
                name,
                generics,
                fields,
            }),
        }
    }

    // --- Expression parsing (the core of the Pratt parser) ---
    fn infix_binding_power(&self, op: &BinaryOp) -> (u8, u8) {
        match op {
            BinaryOp::Equal | BinaryOp::NotEqual => (1, 2),
            BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual => {
                (3, 4)
            }
            BinaryOp::Plus | BinaryOp::Minus => (5, 6),
            BinaryOp::Star | BinaryOp::Slash => (7, 8),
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

    // binding_power: how tightly the current operator binds.
    fn parse_expr(&mut self, min_bp: u8) -> Expr {
        // 1. Prefix handling: literals, variables, (, [
        let mut left = match self.current_token {
            Some(Token::IntegerLiteral | Token::FloatLiteral) => self.parse_numeric_literal(),
            Some(Token::KwTrue | Token::KwFalse) => {
                let value = self.check(Token::KwTrue);
                self.advance();
                Expr::Literal(Literal::Bool(value))
            }
            Some(Token::Minus) => {
                self.advance();
                // The magnitude of i64::MIN cannot be parsed as a positive i64.
                if self.check(Token::IntegerLiteral) && self.current_slice == "9223372036854775808"
                {
                    self.advance();
                    Expr::Literal(Literal::Int(i64::MIN))
                } else {
                    let operand = self.parse_expr(9);
                    match operand {
                        Expr::Literal(Literal::Int(value)) if value != i64::MIN => {
                            Expr::Literal(Literal::Int(-value))
                        }
                        Expr::Literal(Literal::Float(value)) => {
                            Expr::Literal(Literal::Float(-value))
                        }
                        operand => Expr::Negate(Box::new(operand)),
                    }
                }
            }
            Some(Token::Identifier) => {
                let ident = self.parse_identifier();
                Expr::Variable(ident)
            }
            Some(Token::StringLiteral) => {
                let val = self.current_slice.to_string();
                self.advance();
                Expr::Literal(Literal::String(val))
            }
            Some(Token::LBracket) => self.parse_array_literal(),
            Some(Token::LParen) => {
                self.advance(); // consume '('
                let start = self.lexer.span().start;
                let expr = self.parse_expr(0);
                let expr = if self.check(Token::Pipe) {
                    Expr::Generator(Box::new(self.parse_qualified(expr, start, Token::RParen)))
                } else if self.check(Token::Comma) {
                    let mut items = vec![expr];
                    while self.check(Token::Comma) {
                        self.advance();
                        if self.check(Token::RParen) {
                            break;
                        }
                        items.push(self.parse_expr(0));
                    }
                    Expr::Tuple(items)
                } else {
                    expr
                };
                self.expect(Token::RParen, "Expected ')' after expression");
                expr
            }
            _ => {
                self.report_error(&format!(
                    "Unexpected token in expression: {:?}",
                    self.current_token
                ));
                let span = self.lexer.span();
                // Consume the unexpected token to avoid infinite loop
                self.advance();
                return Expr::Error(span);
            }
        };

        // 2. Infix / postfix handling: +, *, ., [, (
        loop {
            let op = match self.current_token {
                Some(Token::Plus) => BinaryOp::Plus,
                Some(Token::Star) => BinaryOp::Star,
                Some(Token::Minus) => BinaryOp::Minus,
                Some(Token::Slash) => BinaryOp::Slash,
                Some(Token::Eq) => BinaryOp::Equal,
                Some(Token::Ne) => BinaryOp::NotEqual,
                Some(Token::Lt) => BinaryOp::Less,
                Some(Token::Le) => BinaryOp::LessEqual,
                Some(Token::Gt) => BinaryOp::Greater,
                Some(Token::Ge) => BinaryOp::GreaterEqual,
                Some(Token::Dot) => {
                    // Member/swizzle access
                    self.advance();
                    let member = self.parse_identifier();
                    left = Expr::MemberAccess {
                        target: Box::new(left),
                        member,
                    };
                    continue;
                }
                Some(Token::DoubleColon) => {
                    // turbo-fish style generic call: function::<T1, T2>(args...)
                    let (l_bp, _) = (11, 12);
                    if l_bp < min_bp {
                        break;
                    }
                    self.advance(); // consume '::'

                    // foo::
                    if self.check(Token::Lt) {
                        // '<' begin, turbo-fish generic
                        // generic parm list
                        let generics = self.parse_generic_argument_list();
                        if self.check(Token::LParen) {
                            let args = self.parse_argument_list();
                            left = Expr::Call {
                                func: Box::new(left),
                                generics,
                                args,
                            };
                        } else {
                            // TODO:: maybe foo::<T1, T2> is also valid grammar?
                            // for example, it refer to a function pointer or so.
                            // But for simplicity, we don't support it now.
                            self.report_error("Expected '(' after generic arguments");
                            let span = self.lexer.span();
                            // Consume the unexpected token to avoid infinite loop
                            if self.current_token.is_some() {
                                self.advance();
                            }
                            return Expr::Error(span);
                        }
                        continue;
                    } else {
                        // namespace access like foo::current
                        let ident = self.parse_identifier();
                        left = Expr::NamespaceAccess {
                            namespace: Box::new(left),
                            member: ident,
                        };
                        continue;
                    }
                }
                Some(Token::LParen) => {
                    // func call: function(args...)
                    //
                    let (l_bp, _) = (11, 12);

                    if l_bp < min_bp {
                        break;
                    }

                    let args = self.parse_argument_list();
                    left = Expr::Call {
                        func: Box::new(left),
                        generics: Vec::new(),
                        args,
                    };
                    continue;
                }
                Some(Token::LBracket) => {
                    // Indexing/Einsum: variable[i, j]
                    // Unlike parse_array above, the [ here follows an expression.
                    left = self.parse_index_access(left);
                    continue;
                }
                // Some(Token::Assign) => BinaryOp::Assign, // Assignment as an expression
                _ => break, // Stop at a token that cannot be handled here.
            };

            // Get the operator's precedence (binding power).
            let (l_bp, r_bp) = self.infix_binding_power(&op);

            // Stop if the new operator has lower precedence, finishing the current context first.
            if l_bp < min_bp {
                break;
            }

            // Consume the operator.
            if !matches!(self.current_token, Some(Token::Dot) | Some(Token::LBracket)) {
                self.advance();
            }

            // Recursively parse the right-hand side.
            let right = self.parse_expr(r_bp);
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }

        left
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
        let first = self.parse_expr(0);
        if !self.check(Token::DoubleDot) {
            return first;
        }
        self.advance();
        let end = self.parse_expr(0);
        let step = if self.check(Token::KwStep) {
            self.advance();
            Some(self.parse_expr(0))
        } else {
            None
        };
        Expr::Range(Box::new(Range {
            start: first,
            end,
            step,
            span: start..self.previous_end.max(start),
        }))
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
            let head = self.parse_expr(0);
            let qualifier = if is_let || self.check(Token::KwIn) {
                let pattern = Self::binding_pattern(head);
                let value = if is_let {
                    self.expect(Token::Assign, "Expected '=' in qualifier binding");
                    self.parse_expr(0)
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
            if self.check(Token::Comma) {
                self.advance();
            } else {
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
            let expr = self.parse_expr(0);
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

    fn parse_index_access(&mut self, target: Expr) -> Expr {
        self.expect(Token::LBracket, "Expected '[' for index access");
        let mut indices = Vec::new();
        while !self.check(Token::RBracket) && self.current_token.is_some() {
            let expr = self.parse_expr(0);
            indices.push(expr);
            if self.check(Token::Comma) {
                self.advance();
            } else if !self.check(Token::RBracket) {
                // Expected comma or closing bracket, but got something else
                // Synchronize to avoid infinite loop
                self.synchronize_until(&[Token::Comma, Token::RBracket]);
                if self.check(Token::Comma) {
                    self.advance();
                }
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of index access");
        Expr::Index {
            target: Box::new(target),
            indices,
        }
    }
}
