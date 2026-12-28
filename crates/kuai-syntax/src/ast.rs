use crate::name::NameId;
pub use crate::operators::{BinaryOp, DimBinaryOp, DimCompareOp};

pub type Span = std::ops::Range<usize>;
pub const ERROR_IDENT_NAME: &str = "<error_ident>";

#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub file_env: Option<FileEnv>,
    pub stmts: Vec<Stmt>,
    /// A final expression without a semicolon supplies the program's result.
    pub tail: Option<Box<BlockTail>>,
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
pub struct Argument {
    pub name: Option<Ident>,
    pub value: ArgumentValue,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArgumentValue {
    Expr(Expr),
    Attribute(Attribute),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    /// Qualified spelling for existing string-keyed attribute handlers.
    pub name: String,
    pub path: Path,
    pub args: Vec<Argument>,
    /// Includes the parentheses. Distinguishes @a from @a().
    pub args_span: Option<Span>,
    /// The complete @[...] range shared by members of one group.
    pub group_span: Option<Span>,
    /// Includes the leading @ for an ungrouped item.
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileEnv {
    pub entries: Vec<EnvExpr>,
    pub span: Span,
}

/// Static environment references never participate in value expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum EnvExpr {
    Path(Path),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnvDecl {
    pub name: Ident,
    pub members: Vec<EnvMember>,
    pub braces: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnvMember {
    pub kind: EnvMemberKind,
    pub semicolon: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EnvMemberKind {
    Spread(EnvExpr),
    /// An absent source preserves the shorthand spelling.
    Binding {
        name: Ident,
        source: Option<Path>,
    },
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
    pub semicolon: Option<Span>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtImpl {
    Env(EnvDecl),
    Function(FuncDecl),
    Struct(StructDecl),
    VarDecl(VarDecl),
    ShapeLet {
        pattern: ShapePattern,
        value: Expr,
    },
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
    Return(Option<Expr>),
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
    Unit(Span),
    Primitive(PrimitiveType, Span),
    Named {
        name: Ident,
        generics: Vec<TypeExpr>,
        span: Span,
    },
    Tuple {
        items: Vec<TypeExpr>,
        span: Span,
    },
    Comprehension {
        cell: Box<TypeExpr>,
        frame: FramePattern,
        form: ComprehensionForm,
        span: Span,
    },
    Error {
        span: Span,
    },
}

impl TypeExpr {
    pub fn span(&self) -> &Span {
        match self {
            Self::Unit(span)
            | Self::Primitive(_, span)
            | Self::Named { span, .. }
            | Self::Tuple { span, .. }
            | Self::Comprehension { span, .. }
            | Self::Error { span } => span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComprehensionForm {
    /// A cell with an explicit axis list, including the zero-axis suffix `[]`.
    Materialized,
    /// A parenthesized cell and frame separated by `|`.
    Generator,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FramePattern {
    Wildcard(Span),
    Named(Ident),
    Axes(Axes),
    Error(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Axes {
    pub items: Vec<Axis>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Axis {
    Extent { expr: DimExpr, span: Span },
    Hole(Span),
    Splice { name: Ident, span: Span },
    Error(Span),
}

/// Restricted symbolic extent expression. Non-negativity, name resolution and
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
    pub where_clause: Option<WhereClause>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WhereClause {
    pub constraints: Vec<DimConstraint>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DimConstraint {
    Compare {
        left: DimExpr,
        op: DimCompareOp,
        right: DimExpr,
        span: Span,
    },
    Error(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub attributes: Vec<Attribute>,
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<BlockTail>>,
    /// The braces and their contents, excluding leading attributes.
    pub braces: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockTail {
    pub expr: Expr,
    pub span: Span,
}

impl Block {
    pub fn tail_expr(&self) -> Option<&Expr> {
        self.tail.as_ref().map(|tail| &tail.expr)
    }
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
    Unit(Span),
    Block(Box<Block>),
    Literal(Literal),
    Variable(Ident),
    Negate(Box<Expr>),
    Not(Box<Expr>),
    ShapeOf(Box<Expr>),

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
    Shape(ShapePattern),
}

/// Bracketed pattern after `let`. Unlike a type axis, a slot cannot
/// contain arithmetic. Its position and spelling are preserved for binding.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapePattern {
    pub slots: Vec<ShapeSlot>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShapeSlot {
    Name(Ident),
    Hole(Span),
    Rest { name: Ident, span: Span },
    Error(Span),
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
