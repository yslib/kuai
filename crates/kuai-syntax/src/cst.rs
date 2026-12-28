//! A lossless syntax tree over borrowed or owned source. Tokens are stored once in
//! source order, including comments, whitespace and rejected lexemes. Nodes
//! cover half-open token intervals and only store edges to other nodes.
//! Consequently a parent owns the trivia between its children. No trivia
//! needs to be reassigned when a Pratt continuation wraps a completed lhs.

use crate::ast::{BinaryOp, DimBinaryOp, DimCompareOp, Module, Span};
use crate::diagnostic::CompileResult;
use crate::lexer::Token;
use crate::name::Interner;
use logos::Logos;
use std::borrow::Cow;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Module,
    FileEnv,
    EnvList,
    Attribute,
    AttributeGroup,
    AttributeList,
    AttributeItem,
    Path,
    Name,
    Statement,
    Function,
    Prototype,
    WhereClause,
    DimConstraint(DimCompareOp),
    Parameters,
    Parameter,
    Struct,
    Fields,
    Field,
    Environment,
    Members,
    Binding,
    Spread,
    If,
    For,
    Let,
    ShapePattern,
    Rest,
    Return,
    Break,
    Continue,
    Assignment,
    ExprStmt,
    Block,
    Body,
    Tail,
    GenericParameters,
    GenericParameter,
    GenericArguments,
    PrimitiveType,
    NamedType,
    TensorType,
    UnitType,
    TupleType,
    GeneratorType,
    Shape,
    Splice,
    Hole,
    Extent,
    DimInt,
    DimParens,
    DimBinary(DimBinaryOp),
    Unit,
    Literal,
    Negate,
    Not,
    ShapeOf,
    Binary(BinaryOp),
    Conditional,
    Member,
    Namespace,
    Index,
    Indices,
    Call,
    Arguments,
    Argument,
    Parens,
    Tuple,
    Tensor,
    Row,
    Comprehension,
    Generator,
    Qualified,
    Range,
    Bind,
    LetQualifier,
    Filter,
    Error,
}

pub type Parse<'s> = CompileResult<Tree<'s>>;

/// Parse without constructing an AST or interning identifiers. On errors
/// the partial tree still contains every byte of the input. Pass a String
/// to keep the tree and its source together across requests.
pub fn parse<'s>(source: impl Into<Cow<'s, str>>) -> Parse<'s> {
    crate::parser::parse_cst(source.into())
}

#[derive(Debug, Clone, Copy)]
struct Leaf {
    kind: Token,
    start: usize,
}

#[derive(Debug, Clone, Copy)]
struct Id(usize);

#[derive(Debug)]
struct Data {
    kind: Kind,
    tokens: Range<usize>,
    children: Range<usize>,
}

#[derive(Debug)]
pub struct Tree<'s> {
    source: Cow<'s, str>,
    leaves: Vec<Leaf>,
    nodes: Vec<Data>,
    edges: Vec<Id>,
}

#[derive(Clone, Copy)]
pub struct Node<'a> {
    tree: &'a Tree<'a>,
    id: Id,
}

#[derive(Clone, Copy)]
pub struct SyntaxToken<'a> {
    tree: &'a Tree<'a>,
    index: usize,
}

#[derive(Clone, Copy)]
pub enum Element<'a> {
    Node(Node<'a>),
    Token(SyntaxToken<'a>),
}

impl<'s> Tree<'s> {
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn root(&self) -> Node<'_> {
        Node {
            tree: self,
            id: Id(self.nodes.len() - 1),
        }
    }

    /// Deepest node covering a half-open byte range. A cursor belongs to
    /// the node on its right, except at EOF where it selects to the left.
    pub fn covering_node(&self, span: Span) -> Option<Node<'_>> {
        self.source.get(span.clone())?;
        let mut node = self.root();
        while let Some(child) = node.children().find(|child| {
            let range = child.span();
            range.start <= span.start
                && span.end <= range.end
                && (span.start < range.end || span.start == self.source.len())
        }) {
            node = child;
        }
        Some(node)
    }

    /// Children always precede their parent, in left-to-right order. A
    /// consumer can fold the tree with a stack even for a long Pratt chain.
    pub fn postorder(&self) -> impl ExactSizeIterator<Item = Node<'_>> {
        (0..self.nodes.len()).map(|i| Node {
            tree: self,
            id: Id(i),
        })
    }

    pub fn tokens(&self) -> impl DoubleEndedIterator<Item = SyntaxToken<'_>> + ExactSizeIterator {
        (0..self.leaves.len()).map(|index| SyntaxToken { tree: self, index })
    }

    pub fn lower(&self, interner: &mut Interner) -> Module {
        crate::lower::module(self.root(), interner)
    }

    /// Compares the ordered grammar nodes, independent of text and offsets.
    /// In postorder the sequence of (kind, arity) determines the entire tree.
    pub fn same_structure(&self, other: &Tree<'_>) -> bool {
        let signature = |data: &Data| (data.kind, data.children.len());
        self.nodes
            .iter()
            .map(signature)
            .eq(other.nodes.iter().map(signature))
    }

    fn offset(&self, index: usize) -> usize {
        self.leaves
            .get(index)
            .map_or(self.source.len(), |t| t.start)
    }
}

impl<'a> SyntaxToken<'a> {
    pub fn kind(self) -> Token {
        self.tree.leaves[self.index].kind
    }

    pub fn text(self) -> &'a str {
        &self.tree.source[self.span()]
    }

    pub fn span(self) -> Span {
        self.tree.offset(self.index)..self.tree.offset(self.index + 1)
    }
}

impl<'a> Node<'a> {
    fn data(self) -> &'a Data {
        &self.tree.nodes[self.id.0]
    }

    pub fn kind(self) -> Kind {
        self.data().kind
    }

    pub fn span(self) -> Span {
        let tokens = &self.data().tokens;
        self.tree.offset(tokens.start)..self.tree.offset(tokens.end)
    }

    pub fn text(self) -> &'a str {
        &self.tree.source[self.span()]
    }

    pub fn children(self) -> impl DoubleEndedIterator<Item = Self> + ExactSizeIterator + 'a {
        self.tree.edges[self.data().children.clone()]
            .iter()
            .map(move |&id| Self {
                tree: self.tree,
                id,
            })
    }

    pub fn tokens(
        self,
    ) -> impl DoubleEndedIterator<Item = SyntaxToken<'a>> + ExactSizeIterator + 'a {
        self.data().tokens.clone().map(move |index| SyntaxToken {
            tree: self.tree,
            index,
        })
    }

    /// Direct children, with all intervening leaves, in original source order.
    pub fn elements(self) -> impl Iterator<Item = Element<'a>> + 'a {
        let mut children = self.children().peekable();
        let mut cursor = self.data().tokens.start;
        std::iter::from_fn(move || {
            if let Some(child) = children.next_if(|n| n.data().tokens.start == cursor) {
                cursor = child.data().tokens.end;
                return Some(Element::Node(child));
            }
            if cursor == self.data().tokens.end {
                return None;
            }
            let token = SyntaxToken {
                tree: self.tree,
                index: cursor,
            };
            cursor += 1;
            Some(Element::Token(token))
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Mark {
    start: usize,
    child: usize,
}

/// Completed children stay on a stack until their parent is closed. Reusing
/// a mark wraps the previous expression without copying its descendants.
pub(crate) struct Builder<'s> {
    tree: Tree<'s>,
    pending: Vec<Id>,
}

impl<'s> Builder<'s> {
    pub fn new(source: Cow<'s, str>) -> Self {
        let mut leaves = Vec::new();
        let mut end = 0;
        for (result, span) in Token::lexer(&source).spanned() {
            if span.start != end {
                leaves.push(Leaf {
                    kind: Token::Whitespace,
                    start: end,
                });
            }
            let kind = result.unwrap_or(Token::Invalid);
            leaves.push(Leaf {
                kind,
                start: span.start,
            });
            end = span.end;
        }
        if end < source.len() {
            leaves.push(Leaf {
                kind: Token::Whitespace,
                start: end,
            });
        }
        let capacity = leaves.len() / 2;
        Self {
            tree: Tree {
                source,
                leaves,
                nodes: Vec::with_capacity(capacity),
                edges: Vec::with_capacity(capacity),
            },
            pending: Vec::new(),
        }
    }

    pub fn kind(&self, index: usize) -> Option<Token> {
        self.tree.leaves.get(index).map(|t| t.kind)
    }

    pub fn span(&self, index: usize) -> Span {
        self.tree.offset(index)..self.tree.offset(index + 1)
    }

    pub fn text(&self, index: usize) -> &str {
        &self.tree.source[self.span(index)]
    }

    pub fn mark(&self, start: usize) -> Mark {
        Mark {
            start,
            child: self.pending.len(),
        }
    }

    pub fn complete(&mut self, mark: Mark, end: usize, kind: Kind) {
        // Missing children at a delimiter are zero-width. Include the trivia
        // up to that position so a recovered subtree still partitions its span.
        let end = self.pending[mark.child..]
            .last()
            .map_or(end, |id| end.max(self.tree.nodes[id.0].tokens.end));
        let first = self.tree.edges.len();
        self.tree.edges.extend(self.pending.drain(mark.child..));
        self.pending.push(Id(self.tree.nodes.len()));
        self.tree.nodes.push(Data {
            kind,
            tokens: mark.start..end.max(mark.start),
            children: first..self.tree.edges.len(),
        });
    }

    pub fn finish(mut self) -> Tree<'s> {
        self.complete(
            Mark { start: 0, child: 0 },
            self.tree.leaves.len(),
            Kind::Module,
        );
        self.tree
    }
}
