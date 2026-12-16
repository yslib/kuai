//! Types own their delimiters. Only an extent slot enters the restricted
//! dimension Pratt parser. Neither a frame nor a splice is a value expression.
use super::*;

impl Parser<'_> {
    pub(super) fn parse_generic_param_list(&mut self) -> Vec<GenericParam> {
        self.advance(); // '<'
        let mut params = Vec::new();
        if self.check(Token::Gt) {
            self.report_error("Expected a generic parameter");
        }
        while self.current_token.is_some() && !self.check(Token::Gt) {
            let start = self.lexer.span().start;
            let name = self.parse_identifier();
            let bound = self.eat(Token::Colon).then(|| self.parse_type_expr());
            let default_type = self.eat(Token::Assign).then(|| self.parse_type_expr());
            params.push(GenericParam {
                name,
                bound,
                default_type,
                span: start..self.previous_end.max(start),
            });
            if !self.eat(Token::Comma) {
                break;
            }
        }
        self.expect(Token::Gt, "Expected '>' after generic parameters");
        params
    }

    pub(super) fn parse_generic_argument_list(&mut self) -> Vec<TypeExpr> {
        self.advance(); // '<'
        let mut args = Vec::new();
        if self.check(Token::Gt) {
            self.report_error("Expected a type argument");
        }
        while self.current_token.is_some() && !self.check(Token::Gt) {
            let arg = self.parse_type_expr();
            if matches!(arg, TypeExpr::Error { .. }) {
                self.synchronize_until(&[Token::Comma, Token::Gt, Token::LBrace]);
            }
            args.push(arg);
            if !self.eat_type_comma() {
                break;
            }
        }
        self.expect(Token::Gt, "Expected '>' after generic arguments");
        args
    }

    // If a nested list is missing its closer, leave ", next: ..." for
    // the enclosing parameter, field or generic parameter list.
    fn eat_type_comma(&mut self) -> bool {
        if !self.check(Token::Comma) {
            return false;
        }
        let mut ahead = self.lexer.clone();
        if ahead.next() == Some(Ok(Token::Identifier)) && ahead.next() == Some(Ok(Token::Colon)) {
            return false;
        }
        self.advance();
        true
    }

    pub(super) fn parse_type_expr(&mut self) -> TypeExpr {
        let span = self.lexer.span();
        if self.eat(Token::LParen) {
            return self.parse_parenthesized_type(span.start);
        }
        let start = span.start;
        let base = if let Some(primitive) = self
            .current_token
            .as_ref()
            .and_then(PrimitiveType::from_token)
        {
            self.advance();
            TypeExpr::Primitive(primitive, span)
        } else if self.check(Token::Identifier) {
            let name = self.parse_identifier();
            let generics = if self.check(Token::Lt) {
                self.parse_generic_argument_list()
            } else {
                Vec::new()
            };
            TypeExpr::Named {
                name,
                generics,
                span: start..self.previous_end,
            }
        } else {
            self.report_error("Expected type expression");
            return TypeExpr::Error { span };
        };
        if !self.check(Token::LBracket) {
            return base;
        }
        let shape = self.parse_type_shape();
        TypeExpr::Tensor {
            base: Box::new(base),
            shape,
            span: start..self.previous_end,
        }
    }

    fn parse_parenthesized_type(&mut self, start: usize) -> TypeExpr {
        if self.eat(Token::RParen) {
            return TypeExpr::Unit(start..self.previous_end);
        }

        let first = self.parse_type_expr();
        if self.eat(Token::Pipe) {
            let frame = self.parse_frame_pattern();
            if !self.eat(Token::RParen) {
                if !matches!(frame, FramePattern::Error(_)) {
                    self.report_error("Expected ')' after generator frame");
                }
                self.recover_type_paren();
            }
            return TypeExpr::Generator {
                cell: Box::new(first),
                frame,
                span: start..self.previous_end,
            };
        }

        if !self.check(Token::Comma) {
            self.report_error("Expected ',' for a tuple type or '|' for a generator type");
            self.recover_type_paren();
            return TypeExpr::Error {
                span: start..self.previous_end,
            };
        }

        let mut items = vec![first];
        while self.eat_type_comma() && !self.check(Token::RParen) {
            items.push(self.parse_type_expr());
        }
        if self.check(Token::Pipe) {
            self.report_error("Parenthesize the tuple cell before '|' in a generator type");
            self.advance();
            self.parse_frame_pattern();
        }
        if !self.expect(Token::RParen, "Expected ')' after tuple type") {
            self.recover_type_paren();
        }
        TypeExpr::Tuple {
            items,
            span: start..self.previous_end,
        }
    }

    fn recover_type_paren(&mut self) {
        self.synchronize_until(&[
            Token::RParen,
            Token::Comma,
            Token::Gt,
            Token::Assign,
            Token::Arrow,
            Token::LBrace,
        ]);
        self.eat(Token::RParen);
    }

    fn parse_frame_pattern(&mut self) -> FramePattern {
        match self.current_token {
            Some(Token::Identifier) if self.current_slice == "_" => {
                let span = self.lexer.span();
                self.advance();
                FramePattern::Wildcard(span)
            }
            Some(Token::Identifier) => FramePattern::Named(self.parse_identifier()),
            Some(Token::LBracket) => FramePattern::Shape(self.parse_type_shape()),
            _ => {
                self.report_error("Expected a frame name, '_' or a bracketed shape after '|'");
                FramePattern::Error(self.lexer.span())
            }
        }
    }

    fn parse_type_shape(&mut self) -> TypeShape {
        let start = self.lexer.span().start;
        self.advance(); // '['
        let mut items = Vec::new();
        while self.current_token.is_some() && !self.check(Token::RBracket) {
            let item = self.parse_shape_item();
            if !self.check(Token::Comma) && !self.check(Token::RBracket) {
                match item {
                    ShapeItem::Splice { .. } => {
                        self.report_error("A splice must occupy a whole shape slot")
                    }
                    ShapeItem::Hole(_) => {
                        self.report_error("A hole must occupy a whole shape slot")
                    }
                    ShapeItem::Extent { .. } => {
                        self.report_error("Expected ',' or ']' after dimension expression")
                    }
                    ShapeItem::Error(_) => {}
                }
                // A function body after an extent can signal a missing ']'.
                if !self.check(Token::LBrace) {
                    self.recover_dimension();
                }
            }
            items.push(item);
            if !self.eat_type_comma() {
                break;
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of shape expression");
        TypeShape {
            items,
            span: start..self.previous_end,
        }
    }

    fn recover_dimension(&mut self) {
        // Keep a generic closer in Wrapper<T[N> but skip a disallowed
        // comparison in T[N > 0] along with the rest of this extent.
        if self.check(Token::Gt)
            && matches!(self.peek(), Some(Token::IntegerLiteral | Token::Identifier))
        {
            self.advance();
        }
        self.synchronize_until(&[
            Token::Comma,
            Token::RBracket,
            Token::RParen,
            Token::Gt,
            Token::Assign,
            Token::Arrow,
        ]);
    }

    fn parse_shape_item(&mut self) -> ShapeItem {
        let span = self.lexer.span();
        if self.eat(Token::DoubleDot) {
            if !self.check(Token::Identifier) || self.current_slice == "_" {
                self.report_error("Expected a splice name after '..'");
                return ShapeItem::Error(span);
            }
            let name = self.parse_identifier();
            return ShapeItem::Splice {
                name,
                span: span.start..self.previous_end,
            };
        }
        if self.check(Token::Identifier) && self.current_slice == "_" {
            self.advance();
            return ShapeItem::Hole(span);
        }
        let expr = self.parse_dim_expr(0);
        if let DimExpr::Error(span) = expr {
            ShapeItem::Error(span)
        } else {
            ShapeItem::Extent {
                expr,
                span: span.start..self.previous_end,
            }
        }
    }

    fn parse_dim_expr(&mut self, min_bp: u8) -> DimExpr {
        let mut left = match self.current_token {
            Some(Token::IntegerLiteral) => {
                let value = match self.current_slice.parse::<i64>() {
                    Ok(value) => DimExpr::Int(value),
                    Err(_) => {
                        self.report_error("Dimension literal is out of range");
                        DimExpr::Error(self.lexer.span())
                    }
                };
                self.advance();
                value
            }
            Some(Token::Identifier) if self.current_slice != "_" => {
                DimExpr::Name(self.parse_identifier())
            }
            Some(Token::LParen) => {
                self.advance();
                let value = self.parse_dim_expr(0);
                if !self.expect(Token::RParen, "Expected ')' after dimension expression") {
                    self.recover_type_paren();
                }
                value
            }
            _ => {
                self.report_error(
                    "Expected integer, dimension name or parenthesized dimension expression",
                );
                let span = self.lexer.span();
                self.recover_dimension();
                return DimExpr::Error(span);
            }
        };

        while let Some((l_bp, op, r_bp)) =
            self.current_token.as_ref().and_then(operators::dim_infix)
        {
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
}
