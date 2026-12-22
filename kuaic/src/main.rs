use clap::Parser;
use driver::compiler::{Compiler, Emit};
use driver::diagnostic::{CompileResult, Severity};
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

    #[arg(long, help = format!("Write one stage to stdout ({})", Emit::names().collect::<Vec<_>>().join(", ")))]
    emit: Option<Emit>,

    /// Source file, or - for stdin.
    #[arg(required_unless_present = "print_libdir")]
    file: Option<PathBuf>,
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
    let result = match args.emit {
        None => compiler.compile_hir(&source).map(|_| String::new()),
        Some(stage) => compiler.emit(&source, stage),
    };
    report(&file, &source, result)
}

fn report(file: &Path, source: &str, result: CompileResult<String>) -> io::Result<ExitCode> {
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
    if let Some(text) = &result.output {
        io::stdout().lock().write_all(text.as_bytes())?;
    }
    Ok(if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
