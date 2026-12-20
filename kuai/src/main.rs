mod diagnostic;
#[allow(dead_code)]
mod highligher;
mod repl;

use clap::Parser as ClapParser;
use kuai_session::{Compiler, Compute, Io, Session, Value, Vendor};
use miette::IntoDiagnostic;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;

#[derive(ClapParser, Debug)]
#[command(
    name = "Kuai",
    version = "0.1.0",
    about = "Kuai Programming Language CLI"
)]
struct Args {
    /// Print the library directory containing std/ and exit.
    #[arg(long, exclusive = true)]
    print_libdir: bool,

    #[arg(short = 'e', long)]
    execute: Option<String>,

    #[arg(short, long)]
    file: Option<PathBuf>,

    #[arg(short = 'l', long = "listen",
        num_args=0..=1,
        default_missing_value = "127.0.0.1:9999",
        require_equals = true)]
    listen: Option<SocketAddr>,
}

fn session(compiler: Compiler, compute: Option<Compute>) -> Session {
    let session = Session::new(compiler);
    match compute {
        Some(compute) => session.with_compute(compute),
        None => session,
    }
}

fn display(value: Value) -> miette::Result<()> {
    let mut output = io::stdout().lock();
    if value != Value::Unit {
        writeln!(output, "{value}").into_diagnostic()?;
    }
    output.flush().into_diagnostic()
}

fn run_script(
    compiler: Compiler,
    compute: Option<Compute>,
    source: &str,
) -> miette::Result<ExitCode> {
    let compiled = compiler.compile(source);
    for diag in &compiled.diagnostics {
        diagnostic::report(diag, source);
    }
    let Some(program) = compiled.output else {
        return Ok(ExitCode::FAILURE);
    };
    let value = session(compiler, compute)
        .run(
            &program,
            &mut Io::new(&mut io::stdin(), &mut io::stdout(), &mut io::stderr()),
        )
        .into_diagnostic()?;
    display(value)?;
    Ok(ExitCode::SUCCESS)
}

fn start_tcp_server(
    compiler: Compiler,
    compute: Option<Compute>,
    addr: SocketAddr,
) -> miette::Result<()> {
    let listener = TcpListener::bind(addr)
        .map_err(|e| miette::miette!("Failed to bind TCP port {addr}: {e}"))?;
    println!("Kuai REPL Listening on {addr}");

    for stream in listener.incoming() {
        let mut source = String::new();
        match stream.and_then(|mut stream| stream.read_to_string(&mut source)) {
            Ok(_) => {
                println!(">> {source}");
                if let Err(error) = run_script(compiler.clone(), compute.clone(), &source) {
                    eprintln!("{error:?}");
                }
            }
            Err(error) => eprintln!("Connection failed: {error}"),
        }
    }
    Ok(())
}

fn main() -> miette::Result<ExitCode> {
    let args = Args::parse();
    if args.print_libdir {
        println!("{}", Compiler::library_root().into_diagnostic()?.display());
        return Ok(ExitCode::SUCCESS);
    }
    let compiler = Compiler::new();
    let compute = if cfg!(feature = "cpu") {
        Some(Compute::new(Vendor::Cpu))
    } else if cfg!(feature = "cuda") {
        Some(Compute::new(Vendor::Cuda))
    } else {
        None
    };
    if let Some(code) = args.execute {
        return run_script(compiler, compute, &code);
    }
    if let Some(path) = args.file {
        let code = std::fs::read_to_string(&path)
            .map_err(|e| miette::miette!("Failed to read file {}: {e}", path.display()))?;
        return run_script(compiler, compute, &code);
    }
    if let Some(addr) = args.listen {
        let compiler = compiler.clone();
        let compute = compute.clone();
        thread::spawn(move || {
            if let Err(error) = start_tcp_server(compiler, compute, addr) {
                eprintln!("TCP server error: {error:?}");
            }
        });
    }
    repl::run(session(compiler, compute))?;
    Ok(ExitCode::SUCCESS)
}
