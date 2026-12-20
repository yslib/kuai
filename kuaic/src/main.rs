use clap::{Parser, ValueEnum};
use driver::compiler::Compiler;
use driver::diagnostic::{CompileResult, Severity};
use std::fmt::Display;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Compile a Kuai script without running it")]
struct Args {
    /// Check syntax and semantics without emitting IR (default).
    #[arg(long, conflicts_with = "emit")]
    check: bool,

    /// Write the selected IR as text to stdout.
    #[arg(long, value_enum)]
    emit: Option<Emit>,

    /// Source file, or - for stdin.
    file: PathBuf,
}

#[derive(Clone, Copy, ValueEnum)]
enum Emit {
    Hir,
    Mir,
    Bytecode,
}

fn main() -> io::Result<ExitCode> {
    let args = Args::parse();
    let source = if args.file.as_os_str() == "-" {
        io::read_to_string(io::stdin().lock())
    } else {
        std::fs::read_to_string(&args.file)
    };
    let source = match source {
        Ok(source) => source,
        Err(error) => {
            eprintln!("{}: {error}", args.file.display());
            return Ok(ExitCode::FAILURE);
        }
    };
    let compiler = Compiler::new();
    match args.emit {
        None | Some(Emit::Hir) => report(&args, &source, compiler.compile_hir(&source)),
        Some(Emit::Mir) => report(&args, &source, compiler.compile_mir(&source)),
        Some(Emit::Bytecode) => report(&args, &source, compiler.compile(&source)),
    }
}

fn report<T: Display>(args: &Args, source: &str, result: CompileResult<T>) -> io::Result<ExitCode> {
    let diagnostic = |offset: usize, level: &str, message: &str| {
        let before = &source[..offset];
        let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        eprintln!(
            "{}:{line}:{column}: {level}: {message}",
            args.file.display()
        );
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
    if args.emit.is_some() {
        write!(io::stdout().lock(), "{program}")?;
    }
    Ok(ExitCode::SUCCESS)
}
