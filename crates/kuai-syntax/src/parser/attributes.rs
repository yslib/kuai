use super::*;

impl Parser<'_> {
    // The caller checks the first identifier. A missing segment must not take
    // the next group separator, declaration or block away from its owner.
    fn parse_path(&mut self) -> Path {
        let start = self.lexer.span().start;
        let mut segments = vec![self.parse_identifier()];
        while self.eat(Token::DoubleColon) {
            if !self.check(Token::Identifier) {
                self.report_error("Expected path segment after '::'");
                break;
            }
            segments.push(self.parse_identifier());
        }
        Path {
            segments,
            span: start..self.previous_end,
        }
    }

    pub(super) fn parse_file_env(&mut self) -> FileEnv {
        let start = self.lexer.span().start;
        self.advance(); // @
        self.advance(); // !
        let mut entries = Vec::new();
        if self.check(Token::LBracket) {
            self.parse_group(
                &mut entries,
                "Expected environment path in file header",
                "File header accepts only environment paths separated by ','",
                |p| EnvExpr::Path(p.parse_path()),
            );
        } else {
            self.report_error("Expected '[' after '@!'");
        }
        FileEnv {
            entries,
            span: start..self.previous_end,
        }
    }

    pub(super) fn parse_attributes(&mut self) -> Vec<Attribute> {
        let mut attributes = Vec::new();
        while self.check(Token::At) {
            if self.at_file_header() {
                self.report_error("File environment header must come first");
                self.parse_file_env();
                continue;
            }
            let start = self.lexer.span().start;
            self.advance();
            match self.current_token {
                Some(Token::Identifier) => attributes.push(self.parse_attribute_item(start)),
                Some(Token::LBracket) => {
                    let first = attributes.len();
                    self.parse_group(
                        &mut attributes,
                        "Expected attribute in attribute group",
                        "Expected ',' or ']' after attribute",
                        |p| p.parse_attribute_item(p.lexer.span().start),
                    );
                    for item in &mut attributes[first..] {
                        item.group_span = Some(start..self.previous_end);
                    }
                }
                _ => {
                    self.report_error("Expected attribute path or '[' after '@'");
                    break;
                }
            }
        }
        attributes
    }

    // File headers and attribute groups are nonempty and allow one trailing
    // comma. Only the latter admit argument lists on their entries.
    fn parse_group<T>(
        &mut self,
        items: &mut Vec<T>,
        missing_item: &str,
        bad_separator: &str,
        parse_item: impl Fn(&mut Self) -> T,
    ) {
        self.advance(); // [
        let boundaries = [Token::Comma, Token::RBracket, Token::LBrace];
        loop {
            if self.check(Token::Identifier) {
                items.push(parse_item(self));
                if !self.check(Token::Comma) && !self.check(Token::RBracket) {
                    self.report_error(bad_separator);
                    self.synchronize_until(&boundaries);
                }
            } else {
                self.report_error(missing_item);
                // A repeated '@' in @[A, @B, C] starts the bad entry, not
                // a new declaration. Skip it before normal synchronization.
                self.eat(Token::At);
                self.synchronize_until(&boundaries);
            }
            if !self.eat(Token::Comma) || self.check(Token::RBracket) {
                break;
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of group");
    }

    fn parse_attribute_item(&mut self, start: usize) -> Attribute {
        let path = self.parse_path();
        let name = path
            .segments
            .iter()
            .map(|segment| self.interner.resolve(&segment.id))
            .collect::<Vec<_>>()
            .join("::");
        let open = self.lexer.span().start;
        let (args, args_span) = if self.eat(Token::LParen) {
            let args = self.parse_arguments_after_open();
            (args, Some(open..self.previous_end))
        } else {
            (Vec::new(), None)
        };
        Attribute {
            name,
            path,
            args,
            args_span,
            group_span: None,
            span: start..self.previous_end,
        }
    }

    // Both @outer(key=@inner) and f(key=@A { x } + y) start with an
    // attribute. Only a block can take a group or continue through Pratt.
    fn parse_argument_value(&mut self) -> ArgumentValue {
        if self.check(Token::Comma) {
            self.report_error("Expected argument before ','");
            return ArgumentValue::Expr(Expr::Error(self.lexer.span()));
        }
        if !self.check(Token::At) {
            return ArgumentValue::Expr(self.parse_expr());
        }
        let start = self.lexer.span().start;
        let mut attributes = self.parse_attributes();
        if self.check(Token::LBrace) {
            return ArgumentValue::Expr(self.parse_block_operand(start, attributes));
        }
        if let Some(item) = attributes.pop()
            && attributes.is_empty()
            && item.group_span.is_none()
        {
            return ArgumentValue::Attribute(item);
        }
        self.report_error("Expected a block after an attribute group or sequence");
        ArgumentValue::Expr(Expr::Error(start..self.previous_end))
    }

    pub(super) fn parse_arguments_after_open(&mut self) -> Vec<Argument> {
        let mut args = Vec::new();
        while self.current_token.is_some() && !self.check(Token::RParen) {
            let start = self.lexer.span().start;
            let name = if self.check(Token::Identifier) && self.peek() == Some(Token::Assign) {
                let name = self.parse_identifier();
                self.advance();
                Some(name)
            } else {
                None
            };
            let value = match self.parse_argument_value() {
                ArgumentValue::Expr(body) if name.is_none() && self.check(Token::Pipe) => {
                    if !args.is_empty() {
                        self.report_error(
                            "A generator mixed with other arguments must be parenthesized",
                        );
                    }
                    let qualified = self.parse_qualified(body, start, Token::RParen);
                    ArgumentValue::Expr(Expr::Generator(Box::new(qualified)))
                }
                value => value,
            };
            args.push(Argument {
                name,
                value,
                span: start..self.previous_end.max(start),
            });
            if !self.check(Token::Comma) && !self.check(Token::RParen) {
                self.report_error("Expected ',' or ')' after argument");
                self.synchronize_until(&[Token::Comma, Token::RParen, Token::LBrace]);
            }
            if !self.eat(Token::Comma) {
                break;
            }
        }
        self.expect(Token::RParen, "Expected ')' at end of argument list");
        args
    }

    pub(super) fn parse_env_decl(&mut self) -> EnvDecl {
        let start = self.lexer.span().start;
        self.advance(); // env
        let name = if self.check(Token::Identifier) {
            self.parse_identifier()
        } else {
            self.report_error("Expected environment name after 'env'");
            Ident {
                id: self.interner.get_or_intern(ERROR_IDENT_NAME),
                span: self.lexer.span(),
            }
        };
        if !self.check(Token::LBrace) {
            self.report_error("Expected '{' after environment name");
            self.synchronize_until(&[Token::LBrace, Token::SemiColon, Token::RBrace]);
        }
        let open = self.lexer.span().start;
        let mut members = Vec::new();
        if self.eat(Token::LBrace) {
            while self.current_token.is_some() && !self.check(Token::RBrace) {
                if let Some(member) = self.parse_env_member() {
                    members.push(member);
                } else {
                    // Within a closed interface, even a misplaced let or
                    // attributed expression belongs to the bad member.
                    if self.has_block_closer() {
                        self.skip_nested_until(&[Token::RBrace], &[]);
                    } else {
                        self.synchronize_until(&[Token::RBrace]);
                    }
                    if !self.eat(Token::SemiColon) {
                        break;
                    }
                }
            }
            self.expect(
                Token::RBrace,
                "Expected '}' at end of environment declaration",
            );
        }
        EnvDecl {
            name,
            members,
            braces: open..self.previous_end.max(open),
            span: start..self.previous_end,
        }
    }

    fn parse_env_member(&mut self) -> Option<EnvMember> {
        let start = self.lexer.span().start;
        let kind = if self.eat(Token::DoubleDot) {
            if !self.check(Token::Identifier) {
                self.report_error("Expected environment path after '..'");
                return None;
            }
            EnvMemberKind::Spread(EnvExpr::Path(self.parse_path()))
        } else if self.check(Token::Identifier) {
            let name = self.parse_identifier();
            let source = if self.eat(Token::Assign) {
                if !self.check(Token::Identifier) {
                    self.report_error("Environment binding source must be a static path");
                    return None;
                }
                Some(self.parse_path())
            } else {
                None
            };
            EnvMemberKind::Binding { name, source }
        } else {
            self.report_error("Expected a binding or spread in environment declaration");
            return None;
        };
        let Some(semicolon) = self.take_semicolon() else {
            let continuation = self.current_token.as_ref().and_then(operators::tail);
            self.report_error(match kind {
                EnvMemberKind::Binding {
                    source: Some(_), ..
                } if continuation.is_some() => "Environment binding source must be a static path",
                _ if continuation.is_some() => "Only static members are allowed in an environment",
                _ => "Expected ';' after environment member",
            });
            return None;
        };
        Some(EnvMember {
            kind,
            semicolon,
            span: start..self.previous_end,
        })
    }
}
