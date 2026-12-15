use crate::operators::operator_table;
use logos::Logos;

fn line_comment(lex: &mut logos::Lexer<Token>) -> logos::Skip {
    if let Some(len) = lex.remainder().find('\n') {
        lex.bump(len);
    } else {
        lex.bump(lex.remainder().len());
    }
    logos::Skip
}

// Logos needs the complete enum at derive time. Append the operator spellings
// to the ordinary tokens and delimiters declared below.
macro_rules! define_tokens {
    ({ $($ordinary:tt)* } $($operator:ident $symbol:literal $roles:tt)*) => {
        #[derive(Logos, Debug, PartialEq, Clone)]
        #[logos(skip r"[ \t\r\n\f]+")]
        pub enum Token {
            $($ordinary)*
            $(#[token($symbol)] $operator,)*
        }
    };
}

operator_table!(define_tokens, {
    // ============================================
    // 1. Keywords
    // ============================================
    #[token("func")]
    KwFunc,

    #[token("struct")]
    KwStruct,

    #[token("import")]
    KwImport,

    #[token("return")]
    KwReturn,

    #[token("let")]
    KwLet,

    #[token("dim")]
    KwDim,

    // KwIf is also an expression operator, declared in operator_table.
    #[token("else")]
    KwElse,

    #[token("for")]
    KwFor,

    #[token("in")]
    KwIn,

    #[token("step")]
    KwStep,

    #[token("break")]
    KwBreak,

    #[token("continue")]
    KwContinue,

    #[token("true")]
    KwTrue,
    #[token("false")]
    KwFalse,

    // Primitive type keywords (reserved even with gradual typing).
    #[token("bool")]
    TypeBool,
    #[token("char")]
    TypeChar,
    #[token("i8")]
    TypeI8,
    #[token("i16")]
    TypeI16,
    #[token("i32")]
    TypeI32,
    #[token("i64")]
    TypeI64,
    #[token("f32")]
    TypeF32,
    #[token("f64")]
    TypeF64,

    // ============================================
    // 2. Attributes - the main extension point
    // ============================================
    // Match @ followed by an identifier, such as @kernel or @swizzle_set.
    // slice() includes the @ prefix, which can be removed during parsing.
    #[regex(r"@[a-zA-Z_][a-zA-Z0-9_]*")]
    Attribute,

    // ============================================
    // 3. Literals
    // ============================================
    // Floating-point numbers: supports 1.0, 0.1, .5, 1.2e-5.
    // A leading minus is an operator, so x-1 and x - 1 tokenize identically.
    // Note: must precede Integer or use a greedier match.
    #[regex(r"(?:0|[1-9]\d*)\.\d+(?:[eE][+-]?\d+)?")]
    #[regex(r"\.\d+(?:[eE][+-]?\d+)?")]
    FloatLiteral,

    // Integers
    #[regex(r"(?:0|[1-9]\d*)")]
    IntegerLiteral,

    // String literals (for import "path" or attribute arguments).
    #[regex(r#""([^"\\]|\\[\s\S])*""#)]
    StringLiteral,

    // ============================================
    // 4. Identifiers
    // ============================================
    // Variable names, function names, and swizzle components.
    // For example, .xyz is tokenized as Dot followed by Identifier.
    #[regex(r"[a-zA-Z_][a-zA-Z0-9_]*")]
    Identifier,

    // ============================================
    // 5. Symbols & Operators
    // ============================================
    #[token("..")]
    DoubleDot, // range

    #[token("|")]
    Pipe,

    #[token(",")]
    Comma,

    #[token(":")]
    Colon,

    #[token(";")]
    SemiColon,

    #[token("=")]
    Assign,

    #[token("->")]
    Arrow, // Function return type arrow.

    // Brackets
    #[token(")")]
    RParen,
    #[token("]")]
    RBracket,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,

    // Comment handling (Logos ignores the matched text when the callback returns Skip).
    #[regex(r"//", line_comment)]
    Comment,
});

pub fn check_balanced(source: &str) -> (bool, i32) {
    let lexer = Token::lexer(source);
    let mut depth = 0;
    let mut has_token = false;

    for token in lexer {
        has_token = true;
        match token {
            Ok(Token::LBracket) | Ok(Token::LBrace) => depth += 1,
            Ok(Token::RBracket) | Ok(Token::RBrace) => {
                depth -= 1;
            }
            _ => {}
        }
    }
    (has_token && depth <= 0, depth)
}
