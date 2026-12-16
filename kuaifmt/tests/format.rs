use kuaifmt::{FormatError, FormatOptions, format_source};
use std::path::Path;

fn formatted(input: &str) -> String {
    format_source(input, FormatOptions::default()).unwrap()
}

#[test]
fn readable_source() {
    let input = "@kernel(threads=256)func matmul<T>(A:T[I,K],B:T[K,J])->T[I,J]{return [sum(A[i,k]*B[k,j]|k in K)|i in I,j in J];}";
    let expected = concat!(
        "@kernel(threads = 256)\n",
        "func matmul<T>(A: T[I, K], B: T[K, J]) -> T[I, J] {\n",
        "    return [sum(A[i, k] * B[k, j] | k in K) | i in I, j in J];\n",
        "}\n",
    );
    assert_eq!(formatted(input), expected);
    assert_eq!(formatted(expected), expected);
}

#[test]
fn grammar_roles_and_exact_spelling() {
    let input = concat!(
        "func f<T>(x:Vec<T>)->f32[N+2*M];",
        "let x=cast::<f32>(-foo(x)[i].value);",
        "let y=(a<b) if p else .500;",
        "let z=[1 2;3 4];",
    );
    let expected = concat!(
        "func f<T>(x: Vec<T>) -> f32[N + 2 * M];\n",
        "let x = cast::<f32>(-foo(x)[i].value);\n",
        "let y = (a < b) if p else .500;\n",
        "let z = [1 2; 3 4];\n",
    );
    assert_eq!(formatted(input), expected);
}

#[test]
fn comments_and_strings_are_not_rewritten() {
    let input = concat!(
        "// heading\r\n",
        "let x=\"a // literal\"; // trailing\r\n",
        "\r\n",
        "func f(x:i32){\r\n",
        "// comment\r\n",
        "return x; // result\r\n",
        "}\r\n",
    );
    let expected = concat!(
        "// heading\n",
        "let x = \"a // literal\"; // trailing\n",
        "\n",
        "func f(x: i32) {\n",
        "    // comment\n",
        "    return x; // result\n",
        "}\n",
    );
    assert_eq!(formatted(input), expected);
    assert_eq!(formatted(expected), expected);
}

#[test]
fn comments_in_lists_and_named_arguments() {
    let input = "f(name // argument name\n = 1, 2 // last argument\n);";
    let result = formatted(input);
    assert!(result.contains("name // argument name\n"));
    assert!(result.contains("// last argument\n"));
    assert_eq!(formatted(&result), result);
}

#[test]
fn line_width_breaks_delimited_lists() {
    let input = "func process(first_argument:f32[N],second_argument:f32[N])->f32[N];";
    let options = FormatOptions {
        line_width: 45,
        indent_width: 2,
    };
    let result = format_source(input, options).unwrap();
    assert!(result.contains("\n  first_argument:"));
    assert!(result.contains("\n  second_argument:"));
    assert_eq!(format_source(&result, options).unwrap(), result);
}

#[test]
fn invalid_source_is_not_formatted() {
    assert!(matches!(
        format_source("let x = ;", FormatOptions::default()),
        Err(FormatError::Syntax(_))
    ));
    assert!(matches!(
        format_source("let x = 1;#", FormatOptions::default()),
        Err(FormatError::Syntax(_))
    ));
}

#[test]
fn empty_and_comment_only_inputs() {
    assert_eq!(formatted(" \n\r\n\t"), "");
    assert_eq!(formatted("// comment"), "// comment\n");
    assert_eq!(
        formatted("// heading\r\r\nlet a=1; // end\r\r\n"),
        "// heading\nlet a = 1; // end\n"
    );
}

fn ast_dump(source: &str) -> String {
    let mut interner = syntax::name::Interner::new();
    let result = syntax::parser::Parser::new(source, &mut interner).parse();
    assert!(result.is_ok(), "{:?}", result.diagnostics);
    syntax::pretty::print_ast(&result.output.unwrap(), &interner)
}

fn check(input: &str, expected: &str) {
    assert_eq!(formatted(input), expected);
    assert_eq!(formatted(expected), expected);
    assert_eq!(ast_dump(input), ast_dump(expected));
}

#[test]
fn environments_and_frames() {
    check(
        concat!(
            "@ ! [ std :: math,std::io,] @std::statistics env local{.. std::reduction;mean;avg=mean;}",
            "@export(name=\"price\")@[local,gpu(device=0),]",
            "func price<F:Frame>(x:(f32|F))->f32[.. F]{@std::io{print(x);}@std::math{let y=x*x;sqrt(y)}}",
        ),
        concat!(
            "@![std::math, std::io,]\n",
            "@std::statistics\n",
            "env local {\n    ..std::reduction;\n    mean;\n    avg = mean;\n}\n",
            "@export(name = \"price\")\n",
            "@[local, gpu(device = 0),]\n",
            "func price<F: Frame>(x: (f32 | F)) -> f32[..F] {\n",
            "    @std::io {\n        print(x);\n    }\n",
            "    @std::math {\n        let y = x * x;\n        sqrt(y)\n    }\n}\n",
        ),
    );
}

#[test]
fn semicolons_unit_and_singleton_tuples() {
    check(
        "func unit(x:())->();func empty(){}func v(){return;return ();f();f(());let a=(x,);{1};{1}}",
        concat!(
            "func unit(x: ()) -> ();\nfunc empty() {}\nfunc v() {\n",
            "    return;\n    return ();\n    f();\n    f(());\n    let a = (x,);\n",
            "    {\n        1\n    };\n    {\n        1\n    }\n}\n",
        ),
    );
}

#[test]
fn roles_are_contextual_in_adjacent_constructs() {
    check(
        concat!(
            "struct V<T>{x:T y:T, z:(T | [.. F,(N+1)/2,_]),}",
            "let x= [1 -2; 3,-4]; let y=[1 .5];let p=cast :: <Vec<T>> (x) if 1<2 else - -y;",
            "let z=f(a=@inline,b=@unroll(factor=2));",
            "let w=@E{x} if p else {y};let a=@A{x}[i].field;",
        ),
        concat!(
            "struct V<T> {\n    x: T\n    y: T,\n    z: (T | [..F, (N + 1) / 2, _]),\n}\n",
            "let x = [1 - 2; 3, -4];\nlet y = [1 .5];\n",
            "let p = cast::<Vec<T>>(x) if 1 < 2 else - -y;\n",
            "let z = f(a = @inline, b = @unroll(factor = 2));\n",
            "let w = @E {\n    x\n} if p else {\n    y\n};\n",
            "let a = @A {\n    x\n}[i].field;\n",
        ),
    );
}

#[test]
fn exact_literal_bytes_and_attached_comments() {
    check(
        "func f(){// 注释\r\nlet s=\"a\r\n  b//c\";\r\n\r\n\r\nf(1,// a\n2 // b\n);}",
        "func f() { // 注释\n    let s = \"a\r\n  b//c\";\n\n    f(\n        1, // a\n        2 // b\n    );\n}\n",
    );
}

#[test]
fn operator_chains_do_not_require_a_recursive_formatter() {
    let source = format!("let x={}x;", "x+".repeat(2500));
    let output = formatted(&source);
    assert_eq!(output.matches('+').count(), 2500);
    assert_eq!(formatted(&output), output);
}

#[test]
fn invalid_options_fail_before_parsing() {
    for (line_width, indent_width) in [(19, 4), (501, 4), (80, 0), (80, 17)] {
        assert!(matches!(
            format_source(
                "#",
                FormatOptions {
                    line_width,
                    indent_width
                }
            ),
            Err(FormatError::InvalidOptions)
        ));
    }
}

fn visit(dir: &Path, test: &mut impl FnMut(&Path)) {
    let mut entries = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            visit(&path, test);
        } else if path.extension().is_some_and(|ext| ext == "ku") {
            test(&path);
        }
    }
}

#[test]
fn parser_corpus_is_preserved_and_idempotent() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/kuai-syntax/tests/cases");
    let mut valid_count = 0;
    let mut invalid_count = 0;
    visit(&cases, &mut |path| {
        let input = std::fs::read_to_string(path).unwrap();
        if path.parent().unwrap().ends_with("invalid") {
            assert!(
                matches!(
                    format_source(&input, FormatOptions::default()),
                    Err(FormatError::Syntax(_))
                ),
                "{}: expected error",
                path.display()
            );
            invalid_count += 1;
        } else {
            for width in [40, 100] {
                let options = FormatOptions {
                    line_width: width,
                    ..FormatOptions::default()
                };
                let once = format_source(&input, options)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                assert_eq!(ast_dump(&input), ast_dump(&once), "{}", path.display());
                let twice = format_source(&once, options)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                assert_eq!(once, twice, "{} at width {width}", path.display());
            }
            valid_count += 1;
        }
    });
    assert!(valid_count > 0);
    assert!(invalid_count > 0);
}
