use crate::operators::operator_table;
use logos::Logos;

fn line_comment(lex: &mut logos::Lexer<Token>) {
    let rest = lex.remainder();
    let line = rest.split_once('\n').map_or(rest, |(line, _)| line);
    // Treat a CR run at the line boundary as trivia, including CRCRLF
    // produced by applying Windows line-ending conversion twice.
    lex.bump(line.trim_end_matches('\r').len());
}

// Logos needs the complete enum at derive time. Append the operator spellings
// to the ordinary tokens and delimiters declared below.
macro_rules! define_tokens {
    ({ $($ordinary:tt)* } $($operator:ident $symbol:literal $roles:tt)*) => {
        #[derive(Logos, Debug, PartialEq, Eq, Clone, Copy)]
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

    #[token("where")]
    KwWhere,

    #[token("struct")]
    KwStruct,

    #[token("env")]
    KwEnv,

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
    #[token("@")]
    At,

    #[token("!")]
    Bang,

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

    // String literals.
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
    DoubleDot, // range, shape splice or environment spread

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

    // Keep comments visible to lossless syntax consumers. Whitespace gaps
    // and rejected lexemes become explicit leaves in the CST token stream.
    #[token("//", line_comment)]
    Comment,
    Whitespace,
    Invalid,
});

pub fn check_balanced(source: &str) -> (bool, i32) {
    let lexer = Token::lexer(source);
    let mut depth = 0;
    let mut has_token = false;

    for token in lexer {
        if token == Ok(Token::Comment) {
            continue;
        }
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
