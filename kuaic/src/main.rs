use clap::{Parser, ValueEnum};
use driver::compiler::Compiler;
use driver::diagnostic::{CompileResult, Severity};
use std::fmt::Display;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Compile a Kuai script without running it")]
struct Args {
    /// Print the library directory containing std/ and exit.
    #[arg(long, exclusive = true)]
    print_libdir: bool,

    /// Check syntax and semantics without emitting IR (default).
    #[arg(long, conflicts_with = "emit")]
    check: bool,

    /// Write the selected IR as text to stdout.
    #[arg(long, value_enum)]
    emit: Option<Emit>,

    /// Source file, or - for stdin.
    #[arg(required_unless_present = "print_libdir")]
    file: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Emit {
    Hir,
    Mir,
    Bytecode,
}

fn main() -> io::Result<ExitCode> {
    let args = Args::parse();
    let Some(file) = args.file else {
        println!("{}", Compiler::library_root()?.display());
        return Ok(ExitCode::SUCCESS);
    };
    let source = if file.as_os_str() == "-" {
        io::read_to_string(io::stdin().lock())
    } else {
        std::fs::read_to_string(&file)
    };
    let source = match source {
        Ok(source) => source,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return Ok(ExitCode::FAILURE);
        }
    };
    let compiler = Compiler::new();
    let emit = args.emit.is_some();
    match args.emit {
        None | Some(Emit::Hir) => report(&file, &source, compiler.compile_hir(&source), emit),
        Some(Emit::Mir) => report(&file, &source, compiler.compile_mir(&source), emit),
        Some(Emit::Bytecode) => report(&file, &source, compiler.compile(&source), emit),
    }
}

fn report<T: Display>(
    file: &Path,
    source: &str,
    result: CompileResult<T>,
    emit: bool,
) -> io::Result<ExitCode> {
    let diagnostic = |offset: usize, level: &str, message: &str| {
        let before = &source[..offset];
        let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        eprintln!("{}:{line}:{column}: {level}: {message}", file.display());
    };
    for d in &result.diagnostics {
        let level = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Hint => "hint",
        };
        diagnostic(d.span.start, level, &d.message);
        for label in &d.related {
            diagnostic(label.span.start, "note", &label.message);
        }
    }
    let Some(program) = result.output else {
        return Ok(ExitCode::FAILURE);
    };
    if emit {
        write!(io::stdout().lock(), "{program}")?;
    }
    Ok(ExitCode::SUCCESS)
}
