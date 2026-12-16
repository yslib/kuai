//! Documents are built from direct CST children. The grammar decides which
//! delimiters belong together and what an operator means. This module only
//! chooses spaces, newlines and indentation.
use crate::{FormatError, FormatOptions};
use pretty::{Arena, DocAllocator, DocBuilder};
use syntax::cst::{Element, Kind as K, Node, Tree};
use syntax::lexer::Token as T;

type Doc<'a> = DocBuilder<'a, Arena<'a, ()>>;

pub(crate) fn render(tree: &Tree<'_>, options: FormatOptions) -> Result<String, FormatError> {
    let arena = Arena::new();
    let printer = Printer {
        arena: &arena,
        source: tree.source(),
        indent: options.indent_width as isize,
    };
    let doc = printer.document(tree);
    let mut output = Vec::new();
    doc.1
        .render(options.line_width, &mut output)
        .map_err(FormatError::Render)?;
    if !output.is_empty() {
        output.push(b'\n');
    }
    String::from_utf8(output).map_err(|_| FormatError::Invariant("rendered invalid UTF-8"))
}

struct Printer<'a> {
    arena: &'a Arena<'a, ()>,
    source: &'a str,
    indent: isize,
}

#[derive(Clone, Copy)]
enum Gap {
    Tight,
    Space,
    Line,
    Blank,
    Soft,
}

fn is_block(kind: K) -> bool {
    matches!(kind, K::Body | K::Fields | K::Members)
}

fn is_delimited(kind: K) -> bool {
    is_block(kind)
        || matches!(
            kind,
            K::EnvList
                | K::AttributeList
                | K::Parameters
                | K::GenericParameters
                | K::GenericArguments
                | K::UnitType
                | K::TupleType
                | K::GeneratorType
                | K::Shape
                | K::DimParens
                | K::Unit
                | K::Indices
                | K::Arguments
                | K::Parens
                | K::Tuple
                | K::Tensor
                | K::Comprehension
                | K::Generator
        )
}

fn token(element: Element<'_>) -> Option<T> {
    match element {
        Element::Token(t) => Some(t.kind()),
        Element::Node(_) => None,
    }
}

fn kind(element: Element<'_>) -> Option<K> {
    match element {
        Element::Node(n) => Some(n.kind()),
        Element::Token(_) => None,
    }
}

fn span(element: Element<'_>) -> std::ops::Range<usize> {
    match element {
        Element::Token(t) => t.span(),
        Element::Node(n) => n.span(),
    }
}

impl<'a> Printer<'a> {
    // A normal hardline emits indentation as well. Blank lines and newlines
    // inside string literals must not acquire any indentation.
    fn raw_line(&self) -> Doc<'a> {
        let arena = self.arena;
        arena.nesting(move |level| arena.hardline().nest(-(level as isize)).into_doc())
    }

    fn separator(
        &self,
        parent: K,
        left: Element<'_>,
        right: Element<'_>,
        inline_block: bool,
    ) -> Gap {
        let a = token(left);
        let b = token(right);
        let newlines = || {
            self.source[span(left).end..span(right).start]
                .bytes()
                .filter(|c| *c == b'\n')
                .take(2)
                .count()
        };
        let hard = || {
            if newlines() >= 2 {
                Gap::Blank
            } else {
                Gap::Line
            }
        };

        if a == Some(T::Comment) {
            return hard();
        }
        if b == Some(T::Comment) {
            return if newlines() == 0 { Gap::Space } else { hard() };
        }
        if b == Some(T::Comma) {
            return Gap::Tight;
        }
        if parent == K::Module
            || is_block(parent)
            || (parent == K::Statement
                && matches!(kind(left), Some(K::Attribute | K::AttributeGroup)))
        {
            return hard();
        }
        if matches!(b, Some(T::SemiColon | T::Colon | T::Dot | T::DoubleColon)) {
            return Gap::Tight;
        }
        if a == Some(T::Comma) {
            return Gap::Soft;
        }
        if a == Some(T::SemiColon) || b == Some(T::Pipe) {
            return Gap::Soft;
        }
        if parent == K::Negate && kind(right) == Some(K::Negate) {
            return Gap::Space;
        }
        if matches!(
            a,
            Some(T::Dot | T::DoubleColon | T::DoubleDot | T::At | T::Bang)
        ) || b == Some(T::DoubleDot)
            || parent == K::Negate
        {
            return Gap::Tight;
        }
        match (parent, kind(right)) {
            (K::Prototype | K::Struct, Some(K::GenericParameters))
            | (K::Call | K::NamedType, Some(K::GenericArguments))
            | (K::Prototype, Some(K::Parameters))
            | (K::Call | K::AttributeItem, Some(K::Arguments))
            | (K::Index, Some(K::Indices))
            | (K::TensorType, Some(K::Shape)) => Gap::Tight,
            (K::Binary(_) | K::DimBinary(_) | K::Conditional, _)
                if b.is_some() && !inline_block =>
            {
                Gap::Soft
            }
            (K::Row, _) => Gap::Soft,
            _ => Gap::Space,
        }
    }

    fn document(&self, tree: &'a Tree<'_>) -> Doc<'a> {
        // Keep only the completed siblings. A left-associated operator chain
        // can be much deeper than the parser's own call stack.
        let mut stack = Vec::new();
        let mut items = Vec::new();
        for node in tree.postorder() {
            let base = stack.len() - node.children().len();
            let mut children = stack.drain(base..);
            for item in node.elements() {
                let doc = match item {
                    Element::Node(_) => children.next().expect("completed child"),
                    Element::Token(t) if t.kind() == T::Whitespace => continue,
                    Element::Token(t)
                        if t.kind() == T::StringLiteral && t.text().contains('\n') =>
                    {
                        self.arena.intersperse(
                            t.text().split('\n').map(|s| self.arena.text(s)),
                            self.raw_line(),
                        )
                    }
                    Element::Token(t) => self.arena.text(t.text()),
                };
                // Empty tensor rows have no spelling; their semicolons do.
                if !span(item).is_empty() {
                    items.push((item, doc));
                }
            }
            drop(children);
            stack.push(self.node(node, &mut items));
        }
        stack.pop().expect("module")
    }

    fn sequence(
        &self,
        parent: K,
        mut items: impl Iterator<Item = (Element<'a>, Doc<'a>)>,
        inline_block: bool,
    ) -> Doc<'a> {
        let Some((mut prev, first)) = items.next() else {
            return self.arena.nil();
        };
        let mut rest = self.arena.nil();
        for (item, next) in items {
            let part = match self.separator(parent, prev, item, inline_block) {
                Gap::Tight => next,
                Gap::Space => self.arena.space().append(next),
                Gap::Line => self.arena.hardline().append(next),
                Gap::Blank => self.raw_line().append(self.arena.hardline()).append(next),
                Gap::Soft => self.arena.line().append(next),
            };
            rest = rest.append(part);
            prev = item;
        }
        if !inline_block
            && matches!(
                parent,
                K::Dimensions | K::Binary(_) | K::DimBinary(_) | K::Conditional
            )
        {
            rest = rest.nest(self.indent);
        }
        first.append(rest)
    }

    fn node(&self, node: Node<'a>, items: &mut Vec<(Element<'a>, Doc<'a>)>) -> Doc<'a> {
        let parent = node.kind();
        if is_delimited(parent) {
            let (_, close) = items.pop().expect("closing delimiter");
            let mut items = items.drain(..);
            let (opener, open) = items.next().expect("opening delimiter");
            let Some(&(first, _)) = items.as_slice().first() else {
                return open.append(close);
            };
            let block = is_block(parent);
            let before = if token(first) == Some(T::Comment)
                && !self.source[span(opener).end..span(first).start].contains('\n')
            {
                self.arena.space()
            } else if block {
                self.arena.hardline()
            } else {
                self.arena.line_()
            };
            let last = items.as_slice().last().unwrap().0;
            let after = if block || token(last) == Some(T::Comment) {
                self.arena.hardline()
            } else {
                self.arena.line_()
            };
            let body = before
                .append(self.sequence(parent, items, false))
                .nest(self.indent);
            let doc = open.append(body).append(after).append(close);
            return if block { doc } else { doc.group() };
        }
        // Preserve the natural junction in expressions such as
        // `{ x } if cond else { y }` even when both blocks span lines.
        let inline_block = matches!(parent, K::Binary(_) | K::Conditional)
            && items.iter().any(|(e, _)| kind(*e) == Some(K::Block));
        let doc = self.sequence(parent, items.drain(..), inline_block);
        match parent {
            K::Qualified
            | K::Row
            | K::Dimensions
            | K::Binary(_)
            | K::DimBinary(_)
            | K::Conditional => doc.group(),
            _ => doc,
        }
    }
}
