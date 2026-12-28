use syntax::ast::{Expr, StmtImpl};
use syntax::cst::{self, Element, Kind, Node};
use syntax::lexer::{Token, check_balanced};
use syntax::name::Interner;

fn reconstruct(node: Node<'_>, output: &mut String, case: &str) {
    let start = output.len();
    for item in node.elements() {
        match item {
            Element::Node(child) => reconstruct(child, output, case),
            Element::Token(t) => {
                let offset = output.len();
                output.push_str(t.text());
                assert_eq!(t.span(), offset..output.len(), "{case}");
            }
        }
    }
    assert_eq!(node.span(), start..output.len(), "{case}");
    assert_eq!(node.text(), &output[start..], "{case}");
}

fn assert_lossless(case: &str, input: &str) {
    let tree = cst::parse(input)
        .output
        .unwrap_or_else(|| panic!("{case}: missing syntax tree"));
    let mut text = String::with_capacity(input.len());
    reconstruct(tree.root(), &mut text, case);
    assert_eq!(text, input, "{case}");
    let tokens: String = tree.tokens().map(|t| t.text()).collect();
    assert_eq!(tokens, input, "{case}");
}

#[test]
fn covering_node_keeps_the_enclosing_grammar_and_file_offsets() {
    let input = kuai_test::read_case("syntax/functions/valid/where_multiline.ku");
    let start = input.find("N / 2 % 4").unwrap();
    let end = start + "N / 2 % 4".len();
    let tree = cst::parse(input).output.unwrap();
    let node = tree.covering_node(start..end).unwrap();
    assert!(matches!(node.kind(), Kind::DimBinary(_)));
    assert_eq!(node.span(), start..end);
    assert_eq!(node.text(), "N / 2 % 4");
    assert_eq!(tree.covering_node(start..start).unwrap().kind(), Kind::Name);
    let other = tree.source().find("0 < N").unwrap();
    assert_eq!(
        tree.covering_node(start..other + 1).unwrap().kind(),
        Kind::WhereClause
    );
    assert!(tree.covering_node(end..start).is_none());
    assert!(tree.covering_node(0..tree.source().len() + 1).is_none());
    assert!(tree.covering_node(0..4).is_none());
}

#[test]
fn syntax_corpus_is_lossless() {
    kuai_test::cases("syntax", |path| {
        let input = kuai_test::read_case(path);
        assert_lossless(&path.to_string_lossy(), &input);
    });
}

#[test]
fn leaves_partition_the_source_even_after_recovery() {
    for input in [
        "",
        " \t\r\n// 文件结尾",
        " // heading\r\n@![core] \n let x = (1,); // tail\r\n ",
        "func f(){ let x= ; }\n@A func next() {}",
        "env E { bad = f(x,y); ..lib::a; }",
        "let x = [  ; ;  ]; f(,);  // missing argument",
        "let x = ☃ ; broken( \n  @[\n",
        "let y: Wrapper<(T | [M, ]\n; @",
    ] {
        assert_lossless(&format!("{input:?}"), input);
    }
}

#[test]
fn comments_are_trivia_except_inside_literals() {
    let input = " // 注释\r\nf(name // arg\n = \"// text\"); // last";
    let tree = cst::parse(input).output.unwrap();
    let comments: Vec<_> = tree
        .tokens()
        .filter(|t| t.kind() == Token::Comment)
        .map(|t| t.text())
        .collect();
    assert_eq!(comments, ["// 注释", "// arg", "// last"]);
    assert_eq!(check_balanced("// ]}"), (false, 0));
    assert_eq!(check_balanced("[ // ]"), (false, 1));
    assert_eq!(check_balanced("[] // {"), (true, 0));
}

#[test]
fn pratt_wraps_the_lhs_and_only_lowering_discards_parens() {
    let input = "let v = @A { (x) }[i].field + -2 * y;";
    let parsed = cst::parse(input);
    assert!(parsed.is_ok());
    let tree = parsed.output.unwrap();
    let select = |kind| tree.postorder().find(|n| n.kind() == kind).unwrap();
    assert_eq!(select(Kind::Index).text(), "@A { (x) }[i]");
    assert_eq!(select(Kind::Member).text(), "@A { (x) }[i].field");
    assert_eq!(select(Kind::Parens).text(), "(x)");
    assert_eq!(select(Kind::Tail).text(), "(x)");
    assert_eq!(select(Kind::Negate).text(), "-2");
    let mut interner = Interner::new();
    let ast = tree.lower(&mut interner);
    let StmtImpl::VarDecl(v) = &ast.stmts[0].stmt else {
        panic!()
    };
    let Some(Expr::Binary { left, right, .. }) = &v.init else {
        panic!()
    };
    assert!(matches!(**left, Expr::MemberAccess { .. }));
    assert!(matches!(**right, Expr::Binary { .. }));
    assert_eq!(interner.resolve(&v.name.id), "v");
}

#[test]
fn shape_patterns_and_shape_queries_keep_their_own_delimiters() {
    let input = "let [_, // batch\r\n ..B,H,] = #x[i];\n\
                 let lengths = [L | row in rows, let [L] = #row];\n\
                 let w = (#x)[1]; let axes = [H,W];";
    assert_lossless("shape patterns", input);
    let parsed = cst::parse(input);
    assert!(parsed.is_ok(), "{:?}", parsed.diagnostics);
    let tree = parsed.output.unwrap();
    let texts = |kind| {
        tree.postorder()
            .filter(|n| n.kind() == kind)
            .map(|n| n.text())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        texts(Kind::ShapePattern),
        ["[_, // batch\r\n ..B,H,]", "[L]"]
    );
    assert_eq!(texts(Kind::LetQualifier), ["let [L] = #row"]);
    assert_eq!(texts(Kind::ShapeOf), ["#x[i]", "#row", "#x"]);
    assert_eq!(texts(Kind::Index), ["x[i]", "(#x)[1]"]);
    assert_eq!(texts(Kind::Tensor), ["[H,W]"]);
}

#[test]
fn shape_names_use_ordinary_identifiers() {
    let parsed = cst::parse("let dim: Shape = #x; func f(n: dim) -> f32[n];");
    assert!(parsed.is_ok(), "{:?}", parsed.diagnostics);
    let tree = parsed.output.unwrap();
    let names: Vec<_> = tree
        .tokens()
        .filter(|t| t.kind() == Token::Identifier)
        .map(|t| t.text())
        .collect();
    assert_eq!(names, ["dim", "Shape", "x", "f", "n", "dim", "n"]);
    assert!(tree.tokens().any(|t| t.kind() == Token::Hash));
}

#[test]
fn semicolon_changes_block_structure() {
    let tail = cst::parse("func f(){ { x } }").output.unwrap();
    let stmt = cst::parse("func f(){ { x }; }").output.unwrap();
    assert!(!tail.same_structure(&stmt));
    assert_eq!(
        tail.postorder().filter(|n| n.kind() == Kind::Tail).count(),
        2
    );
    assert_eq!(
        stmt.postorder().filter(|n| n.kind() == Kind::Tail).count(),
        1
    );
}

#[test]
fn assignment_and_its_attributed_operand_have_distinct_spans() {
    let source = "@A(x = { 1 }) { x }.field = v;";
    let parsed = cst::parse(source);
    assert!(parsed.is_ok(), "{:?}", parsed.diagnostics);
    let module = parsed.output.unwrap().lower(&mut Interner::new());
    let stmt = &module.stmts[0];
    let StmtImpl::Assignment {
        target: Expr::MemberAccess { target, .. },
        span,
        ..
    } = &stmt.stmt
    else {
        panic!()
    };
    let Expr::Block(block) = &**target else {
        panic!()
    };
    assert_eq!(&source[stmt.span.clone()], source);
    assert_eq!(&source[span.clone()], "{ x }.field = v");
    assert_eq!(&source[block.span.clone()], "@A(x = { 1 }) { x }");
}

#[test]
fn index_qualifiers_preserve_their_own_delimiters() {
    let source = kuai_test::read_case("syntax/comprehension/valid/index_delimiters.ku");
    let parsed = cst::parse(&source);
    assert!(parsed.is_ok(), "{:?}", parsed.diagnostics);
    let tree = parsed.output.unwrap();
    let mut indices = tree.postorder().filter(|n| n.kind() == Kind::Indices);
    for (kind, spelling) in [
        (Kind::Qualified, "[(i,j) | (i,j) in ps]"),
        (Kind::Generator, "[((i,j) | (i,j) in ps)]"),
        (Kind::Comprehension, "[[(i,j) | (i,j) in ps]]"),
    ] {
        let index = indices.next().unwrap();
        assert_eq!(index.text(), spelling);
        assert_eq!(index.children().len(), 1);
        let item = index.children().next().unwrap();
        assert_eq!(item.kind(), kind);
        assert_eq!(item.text(), &spelling[1..spelling.len() - 1]);
        let qualified = if kind == Kind::Qualified {
            item
        } else {
            item.children().next().unwrap()
        };
        assert_eq!(qualified.kind(), Kind::Qualified);
        assert_eq!(qualified.text(), "(i,j) | (i,j) in ps");
    }
}

#[test]
fn where_is_part_of_the_prototype_and_owns_the_trailing_comma() {
    let input = kuai_test::read_case("syntax/functions/valid/where_multiline.ku");
    let tree = cst::parse(&input).output.unwrap();
    let proto = tree
        .postorder()
        .find(|n| n.kind() == Kind::Prototype)
        .unwrap();
    let clause = proto.children().next_back().unwrap();
    assert_eq!(clause.kind(), Kind::WhereClause);
    assert_eq!(clause.span().end, proto.span().end);
    assert_eq!(
        clause.text(),
        &input[input.find("where").unwrap()..input.rfind(',').unwrap() + 1]
    );
    assert_eq!(clause.children().len(), 6);
    for item in clause.children() {
        assert!(matches!(item.kind(), Kind::DimConstraint(_)));
        assert_eq!(item.children().len(), 2);
    }
    assert_lossless(
        "where with CRLF",
        &input.replace("\r\n", "\n").replace('\n', "\r\n"),
    );
}
