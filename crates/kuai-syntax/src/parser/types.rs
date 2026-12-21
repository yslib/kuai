//! Types own their delimiters. Only an extent slot enters the restricted
//! dimension Pratt parser. Neither a frame nor a splice is a value expression.
use super::*;

impl Grammar<'_> {
    pub(super) fn parse_generic_param_list(&mut self) {
        let list = self.mark();
        self.advance();
        if self.check(Token::Gt) {
            self.report_error("Expected a generic parameter");
        }
        while self.current_token.is_some() && !self.check(Token::Gt) {
            let param = self.mark();
            self.parse_identifier();
            if self.eat(Token::Colon) {
                self.parse_type_expr();
            }
            if self.eat(Token::Assign) {
                self.parse_type_expr();
            }
            self.complete(param, K::GenericParameter);
            if !self.eat(Token::Comma) {
                break;
            }
        }
        self.expect(Token::Gt, "Expected '>' after generic parameters");
        self.complete(list, K::GenericParameters);
    }

    pub(super) fn parse_generic_argument_list(&mut self) {
        let args = self.mark();
        self.advance();
        if self.check(Token::Gt) {
            self.report_error("Expected a type argument");
        }
        while self.current_token.is_some() && !self.check(Token::Gt) {
            if self.parse_type_expr() == K::Error {
                self.synchronize_until(&[Token::Comma, Token::Gt, Token::LBrace]);
            }
            if !self.eat_type_comma() {
                break;
            }
        }
        self.expect(Token::Gt, "Expected '>' after generic arguments");
        self.complete(args, K::GenericArguments);
    }

    // If a nested list is missing its closer, leave ", next: ..." for
    // the enclosing parameter, field or generic parameter list.
    fn eat_type_comma(&mut self) -> bool {
        if !self.check(Token::Comma) || self.ahead().take(2).eq([Token::Identifier, Token::Colon]) {
            return false;
        }
        self.advance();
        true
    }

    pub(super) fn parse_type_expr(&mut self) -> K {
        let start = self.mark();
        let mut kind = if self.eat(Token::LParen) {
            self.parse_parenthesized_type()
        } else if self
            .current_token
            .as_ref()
            .and_then(PrimitiveType::from_token)
            .is_some()
        {
            self.advance();
            K::PrimitiveType
        } else if self.check(Token::Identifier) {
            self.parse_identifier();
            if self.check(Token::Lt) {
                self.parse_generic_argument_list();
            }
            K::NamedType
        } else {
            self.report_error("Expected type expression");
            K::Error
        };
        self.complete(start, kind);
        if matches!(kind, K::PrimitiveType | K::NamedType | K::TupleType)
            && self.check(Token::LBracket)
        {
            self.parse_axes();
            kind = K::TensorType;
            self.complete(start, kind);
        }
        if self.check(Token::LBracket) {
            match kind {
                K::UnitType => self.report_error("A unit type cannot have an axis list"),
                K::GeneratorType => {
                    self.report_error("A generator type cannot have an axis suffix")
                }
                K::TensorType => self.report_error("A tensor type can have only one axis list"),
                _ => {}
            }
            // Keep the invalid suffix inside this type, including its commas.
            while self.check(Token::LBracket) {
                self.parse_axes();
            }
            kind = K::Error;
            self.complete(start, kind);
        }
        kind
    }

    fn parse_parenthesized_type(&mut self) -> K {
        if self.eat(Token::RParen) {
            return K::UnitType;
        }
        self.parse_type_expr();
        if self.eat(Token::Pipe) {
            let frame = self.parse_frame_pattern();
            if !self.eat(Token::RParen) {
                if frame != K::Error {
                    self.report_error("Expected ')' after generator frame");
                }
                self.recover_type_paren();
            }
            return K::GeneratorType;
        }
        if !self.check(Token::Comma) {
            self.report_error("Expected ',' for a tuple type or '|' for a generator type");
            self.recover_type_paren();
            return K::Error;
        }
        while self.eat_type_comma() && !self.check(Token::RParen) {
            self.parse_type_expr();
        }
        if self.check(Token::Pipe) {
            self.report_error("Parenthesize the tuple cell before '|' in a generator type");
            self.advance();
            let bad = self.mark();
            self.parse_frame_pattern();
            self.complete(bad, K::Error);
        }
        if !self.expect(Token::RParen, "Expected ')' after tuple type") {
            self.recover_type_paren();
        }
        K::TupleType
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

    fn parse_frame_pattern(&mut self) -> K {
        let frame = self.mark();
        match self.current_token {
            Some(Token::Identifier) if self.text() == "_" => {
                self.advance();
                self.complete(frame, K::Hole);
                K::Hole
            }
            Some(Token::Identifier) => {
                self.parse_identifier();
                K::Name
            }
            Some(Token::LBracket) => {
                self.parse_axes();
                K::Shape
            }
            _ => {
                self.report_error("Expected a frame name, '_' or a bracketed shape after '|'");
                self.complete(frame, K::Error);
                K::Error
            }
        }
    }

    fn parse_axes(&mut self) {
        let axes = self.mark();
        self.advance();
        while self.current_token.is_some() && !self.check(Token::RBracket) {
            let start = self.mark();
            let item = self.parse_axis();
            self.complete(start, item);
            // A missing ']' must leave the outer type delimiter in place.
            if matches!(
                self.current_token,
                None | Some(
                    Token::Assign | Token::Arrow | Token::RParen | Token::LBrace | Token::SemiColon
                )
            ) || (self.check(Token::Gt) && !self.dimension_comparison())
            {
                break;
            }
            if !self.check(Token::Comma) && !self.check(Token::RBracket) {
                match item {
                    K::Splice => self.report_error("A splice must occupy a whole shape slot"),
                    K::Hole => self.report_error("A hole must occupy a whole shape slot"),
                    K::Extent if self.check(Token::KwIn) => {
                        self.report_error("A type axis cannot bind a value with 'in'")
                    }
                    K::Extent if self.check(Token::LParen) => {
                        self.report_error("Function calls are not allowed in dimension expressions")
                    }
                    K::Extent => {
                        self.report_error("Expected ',' or ']' after dimension expression")
                    }
                    _ => {}
                }
                self.recover_dimension();
            }
            if !self.eat_type_comma() {
                break;
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of shape expression");
        self.complete(axes, K::Shape);
    }

    // Keep a generic closer in Wrapper<T[N> but skip a disallowed
    // comparison in T[N > 0] along with the rest of this extent.
    fn dimension_comparison(&self) -> bool {
        self.check(Token::Gt)
            && matches!(self.peek(), Some(Token::IntegerLiteral | Token::Identifier))
    }

    fn recover_dimension(&mut self) {
        if self.dimension_comparison() {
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

    fn parse_axis(&mut self) -> K {
        if self.check(Token::Comma) {
            self.report_error("Expected an axis before ','");
            return K::Error;
        }
        if self.eat(Token::DoubleDot) {
            if !self.check(Token::Identifier) || self.text() == "_" {
                self.report_error("Expected a splice name after '..'");
                return K::Error;
            }
            self.parse_identifier();
            return K::Splice;
        }
        if self.check(Token::Identifier) && self.text() == "_" {
            self.advance();
            return K::Hole;
        }
        if self.parse_dim_expr(0) == K::Error {
            K::Error
        } else {
            K::Extent
        }
    }

    fn parse_dim_expr(&mut self, min_bp: u8) -> K {
        let start = self.mark();
        let mut kind = match self.current_token {
            Some(Token::IntegerLiteral) => {
                let valid = self.text().parse::<i64>().is_ok();
                if !valid {
                    self.report_error("Dimension literal is out of range");
                }
                self.advance();
                let kind = if valid { K::DimInt } else { K::Error };
                self.complete(start, kind);
                kind
            }
            Some(Token::Identifier) if self.text() == "_" => {
                self.report_error("A hole must occupy a whole axis");
                self.advance();
                self.complete(start, K::Error);
                return K::Error;
            }
            Some(Token::Identifier) => {
                self.parse_identifier();
                K::Name
            }
            Some(Token::LParen) => {
                self.advance();
                let inner = self.parse_dim_expr(0);
                if !self.expect(Token::RParen, "Expected ')' after dimension expression") {
                    self.recover_type_paren();
                }
                self.complete(start, K::DimParens);
                inner
            }
            _ => {
                self.report_error(
                    "Expected integer, dimension name or parenthesized dimension expression",
                );
                self.recover_dimension();
                self.complete(start, K::Error);
                return K::Error;
            }
        };
        while let Some((l_bp, op, r_bp)) =
            self.current_token.as_ref().and_then(operators::dim_infix)
        {
            if l_bp < min_bp {
                break;
            }
            self.advance();
            self.parse_dim_expr(r_bp);
            kind = K::DimBinary(op);
            self.complete(start, kind);
        }
        kind
    }
}
