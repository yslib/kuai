use super::*;

#[derive(Default)]
pub(super) struct Attributes {
    pub any: bool,
    single: bool,
}

impl Grammar<'_> {
    fn parse_path(&mut self) {
        let path = self.mark();
        self.parse_identifier();
        while self.eat(Token::DoubleColon) {
            if !self.check(Token::Identifier) {
                self.report_error("Expected path segment after '::'");
                break;
            }
            self.parse_identifier();
        }
        self.complete(path, K::Path);
    }

    pub(super) fn parse_file_env(&mut self) {
        let header = self.mark();
        self.advance(); // @
        self.advance(); // !
        if self.check(Token::LBracket) {
            self.parse_group(
                K::EnvList,
                "Expected environment path in file header",
                "File header accepts only environment paths separated by ','",
                Self::parse_path,
            );
        } else {
            self.report_error("Expected '[' after '@!'");
        }
        self.complete(header, K::FileEnv);
    }

    pub(super) fn parse_attributes(&mut self) -> Attributes {
        let mut attrs = Attributes::default();
        while self.check(Token::At) {
            let start = self.mark();
            if self.at_file_header() {
                self.report_error("File environment header must come first");
                self.parse_file_env();
                self.complete(start, K::Error);
                continue;
            }
            self.advance();
            match self.current_token {
                Some(Token::Identifier) => {
                    self.parse_attribute_item();
                    self.complete(start, K::Attribute);
                    attrs.single = !attrs.any;
                    attrs.any = true;
                }
                Some(Token::LBracket) => {
                    let nonempty = self.parse_group(
                        K::AttributeList,
                        "Expected attribute in attribute group",
                        "Expected ',' or ']' after attribute",
                        Self::parse_attribute_item,
                    );
                    self.complete(start, K::AttributeGroup);
                    if nonempty {
                        attrs.single = false;
                        attrs.any = true;
                    }
                }
                _ => {
                    self.report_error("Expected attribute path or '[' after '@'");
                    self.complete(start, K::Error);
                    break;
                }
            }
        }
        attrs
    }

    fn parse_group(
        &mut self,
        kind: K,
        missing_item: &str,
        bad_separator: &str,
        parse_item: fn(&mut Self),
    ) -> bool {
        let mut nonempty = false;
        let group = self.mark();
        self.advance(); // [
        let boundaries = [Token::Comma, Token::RBracket, Token::LBrace];
        loop {
            if self.check(Token::Identifier) {
                parse_item(self);
                nonempty = true;
                if !self.check(Token::Comma) && !self.check(Token::RBracket) {
                    self.report_error(bad_separator);
                    self.synchronize_until(&boundaries);
                }
            } else {
                self.report_error(missing_item);
                // A repeated '@' in @[A, @B, C] starts the bad entry.
                self.eat(Token::At);
                self.synchronize_until(&boundaries);
            }
            if !self.eat(Token::Comma) || self.check(Token::RBracket) {
                break;
            }
        }
        self.expect(Token::RBracket, "Expected ']' at end of group");
        self.complete(group, kind);
        nonempty
    }

    fn parse_attribute_item(&mut self) {
        let item = self.mark();
        self.parse_path();
        let args = self.mark();
        if self.eat(Token::LParen) {
            self.parse_arguments_after_open(args);
        }
        self.complete(item, K::AttributeItem);
    }

    // Both @outer(key=@inner) and f(key=@A { x } + y) start with an
    // attribute. Only a block can take a group or continue through Pratt.
    fn parse_argument_value(&mut self) -> bool {
        let start = self.mark();
        if self.check(Token::Comma) {
            self.report_error("Expected argument before ','");
            self.complete(start, K::Error);
        } else if self.check(Token::At) {
            let attrs = self.parse_attributes();
            if self.check(Token::LBrace) {
                self.parse_block_operand(start);
            } else if attrs.single {
                return false;
            } else {
                self.report_error("Expected a block after an attribute group or sequence");
                self.complete(start, K::Error);
            }
        } else {
            self.parse_expr();
        }
        true
    }

    pub(super) fn parse_arguments_after_open(&mut self, list: Mark) {
        let mut first = true;
        while self.current_token.is_some() && !self.check(Token::RParen) {
            let start = self.mark();
            let named = self.check(Token::Identifier) && self.peek() == Some(Token::Assign);
            if named {
                self.parse_identifier();
                self.advance();
            }
            if self.parse_argument_value() && !named && self.check(Token::Pipe) {
                if !first {
                    self.report_error(
                        "A generator mixed with other arguments must be parenthesized",
                    );
                }
                self.parse_qualified(start, Token::RParen);
            }
            self.complete(start, K::Argument);
            first = false;
            if !self.check(Token::Comma) && !self.check(Token::RParen) {
                self.report_error("Expected ',' or ')' after argument");
                self.synchronize_until(&[Token::Comma, Token::RParen, Token::LBrace]);
            }
            if !self.eat(Token::Comma) {
                break;
            }
        }
        self.expect(Token::RParen, "Expected ')' at end of argument list");
        self.complete(list, K::Arguments);
    }

    pub(super) fn parse_env_decl(&mut self) {
        self.advance();
        if self.check(Token::Identifier) {
            self.parse_identifier();
        } else {
            self.report_error("Expected environment name after 'env'");
            self.complete(self.mark(), K::Error);
        }
        if !self.check(Token::LBrace) {
            self.report_error("Expected '{' after environment name");
            self.synchronize_until(&[Token::LBrace, Token::SemiColon, Token::RBrace]);
        }
        let members = self.mark();
        if self.eat(Token::LBrace) {
            while self.current_token.is_some() && !self.check(Token::RBrace) {
                let member = self.mark();
                if let Some(kind) = self.parse_env_member() {
                    self.complete(member, kind);
                } else {
                    if self.has_block_closer() {
                        self.skip_nested_until(&[Token::RBrace], &[]);
                    } else {
                        self.synchronize_until(&[Token::RBrace]);
                    }
                    let resume = self.eat(Token::SemiColon);
                    self.complete(member, K::Error);
                    if !resume {
                        break;
                    }
                }
            }
            self.expect(
                Token::RBrace,
                "Expected '}' at end of environment declaration",
            );
        }
        self.complete(members, K::Members);
    }

    fn parse_env_member(&mut self) -> Option<K> {
        let mut explicit = false;
        let kind = if self.eat(Token::DoubleDot) {
            if !self.check(Token::Identifier) {
                self.report_error("Expected environment path after '..'");
                return None;
            }
            self.parse_path();
            K::Spread
        } else if self.check(Token::Identifier) {
            self.parse_identifier();
            if self.eat(Token::Assign) {
                explicit = true;
                if !self.check(Token::Identifier) {
                    self.report_error("Environment binding source must be a static path");
                    return None;
                }
                self.parse_path();
            }
            K::Binding
        } else {
            self.report_error("Expected a binding or spread in environment declaration");
            return None;
        };
        if !self.eat(Token::SemiColon) {
            self.report_error(
                match self.current_token.as_ref().and_then(operators::tail) {
                    Some(_) if explicit => "Environment binding source must be a static path",
                    Some(_) => "Only static members are allowed in an environment",
                    None => "Expected ';' after environment member",
                },
            );
            return None;
        }
        Some(kind)
    }
}
