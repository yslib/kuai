use crate::name::NameId;
pub use crate::operators::{BinaryOp, DimBinaryOp};

pub type Span = std::ops::Range<usize>;
pub const ERROR_IDENT_NAME: &str = "<error_ident>";

#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub top_level_attributes: Vec<Attribute>,
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, PartialEq)]
pub struct Ident {
    pub id: NameId,
    pub span: Span,
}

// temporary impls until we have a better way to display interned strings
impl std::fmt::Debug for Ident {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.id)
    }
}

impl std::fmt::Display for Ident {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Argument {
    Positional(Expr),
    Named { name: Ident, value: Expr },
    Attribute(Attribute),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub args: Vec<Argument>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    pub start: Expr,
    pub end: Expr,
    pub step: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ElseBranch {
    Block(Block),
    If(Box<Stmt>),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub segments: Vec<Ident>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DimDecl {
    pub name: Ident,
    pub bound: Option<Expr>, // dim M: 16, multiple 16
    pub value: Option<Expr>, // dim M = 128
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub init: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub attributes: Vec<Attribute>,
    pub stmt: StmtImpl,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtImpl {
    Import(Path),
    Function(FuncDecl),
    Struct(StructDecl),
    DimDecl(Vec<DimDecl>), // support multi-dim declaration: dim M = 128, N = 256
    VarDecl(VarDecl),
    Assignment {
        target: Expr,
        value: Expr,
        span: Span,
    },

    For {
        var: Ident,
        range: Range,
        body: Block,
        span: Span,
    },

    If {
        condtion: Expr,
        then_branch: Block,
        else_branch: Option<ElseBranch>,
    },

    Break(Span),
    Continue(Span),
    Return(Expr),
    Expr(Expr),
    Error {
        span: Span,
    },
}

impl Stmt {
    pub fn get_attributes(&self) -> Option<&Vec<Attribute>> {
        Some(&self.attributes)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrimitiveType {
    Bool,
    Char,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Primitive(PrimitiveType),
    //  Struct or Generic  type like Vector<f32>
    Named {
        name: Ident,

        // Type contexts use angle brackets for type arguments, without turbofish syntax.
        generics: Vec<TypeExpr>,
    },

    // The base type can itself be a type expression.
    // For example: Vector<f32>[128, 128].
    Tensor {
        base: Box<TypeExpr>,
        shape: Vec<DimExpr>,
    },

    Error {
        span: Span,
    },
}

/// Restricted symbolic extent expression. Positivity, name resolution and
/// arithmetic validity are checked by later semantic stages.
#[derive(Debug, Clone, PartialEq)]
pub enum DimExpr {
    Int(i64),
    Name(Ident),
    Binary {
        left: Box<DimExpr>,
        op: DimBinaryOp,
        right: Box<DimExpr>,
    },
    Error(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FuncProto {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
    // maybe there could be attributes later
}

#[derive(Debug, Clone, PartialEq)]
pub struct FuncDecl {
    pub proto: FuncProto,
    pub body: Option<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDecl {
    pub name: Ident,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    pub fields: Vec<FieldDecl>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: TypeExpr,
    pub default_value: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GenericParam {
    pub name: Ident,
    pub bound: Option<TypeExpr>,
    pub default_type: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(Literal),
    Variable(Ident),
    Negate(Box<Expr>),

    // Binary operation: a + b
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },

    /// A value expression, distinct from a statement with block branches.
    Conditional(Box<ConditionalExpr>),

    // Member access: a.b (a field or a swizzle)
    MemberAccess {
        target: Box<Expr>,
        member: Ident,
    },

    // Namespace member access: a::b
    NamespaceAccess {
        namespace: Box<Expr>,
        member: Ident,
    },

    // Indexing/Einsum: a[i, j]
    Index {
        target: Box<Expr>,
        indices: Vec<Expr>,
    },

    // Whitespace or commas separate elements. Semicolons separate rows.
    TensorLiteral {
        rows: Vec<Vec<Expr>>,
        span: Span,
    },

    Tuple(Vec<Expr>),
    Range(Box<Range>),
    /// A qualified expression passed to a consumer without materializing a tensor.
    Generator(Box<QualifiedExpr>),
    /// Bracketed construction; shape and representation are decided after parsing.
    Comprehension(Box<QualifiedExpr>),

    Call {
        func: Box<Expr>, // it's not identity, could be member access or other expression
        generics: Vec<TypeExpr>, // turbo-fish style generics in expressions
        args: Vec<Argument>,
    },

    Error(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConditionalExpr {
    pub then_value: Expr,
    pub condition: Expr,
    pub else_value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QualifiedExpr {
    pub body: Expr,
    pub qualifiers: Vec<Qualifier>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Name(Ident),
    Tuple(Vec<Pattern>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Qualifier {
    Bind { pattern: Pattern, source: Expr },
    Let { pattern: Pattern, value: Expr },
    Filter(Expr),
    Error(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Bool(bool),
    Float(f64),
    Int(i64),
    String(String),
}
