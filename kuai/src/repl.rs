use crate::{diagnostic, display};
use kuai_session::{EvalError, Io, Session, Severity};
use miette::IntoDiagnostic;
use rustyline::error::ReadlineError;
use rustyline::{
    Cmd, ConditionalEventHandler, Config, DefaultEditor, EditMode, Event, EventContext,
    EventHandler, KeyCode, KeyEvent, Modifiers, RepeatCount,
};
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn print_banner() {
    let version = env!("CARGO_PKG_VERSION");
    println!("╔══════════════════════════════════════════════════════════════════════════╗");
    println!("║                                                                          ║");
    println!(
        "║                         🚀 Kuai REPL v{:<7}                            ║",
        version
    );
    println!("║                                                                          ║");
    println!("║   • Type expressions to evaluate                                         ║");
    println!("║   • Ctrl-D / Ctrl-C to exit                                              ║");
    println!("║                                                                          ║");
    println!("╚══════════════════════════════════════════════════════════════════════════╝");
}

// An editor paste has an explicit end, even for a one-line selection.
// Return None so rustyline still performs its normal paste handling.
struct Paste(Arc<AtomicBool>);

impl ConditionalEventHandler for Paste {
    fn handle(&self, _: &Event, _: RepeatCount, _: bool, ctx: &EventContext<'_>) -> Option<Cmd> {
        if ctx.line().is_empty() {
            self.0.store(true, Ordering::Relaxed);
        }
        None
    }
}

fn submit(session: &mut Session, source: &str) -> miette::Result<()> {
    let evaluation = session.eval(
        source,
        &mut Io::new(&mut io::stdin(), &mut io::stdout(), &mut io::stderr()),
    );
    match evaluation.result {
        Ok(value) => display(value)?,
        Err(EvalError::Runtime(error)) => eprintln!("{:?}", miette::miette!("{error}")),
        Err(EvalError::Compile) => {
            if let Some(diag) = evaluation
                .diagnostics
                .iter()
                .filter(|diag| matches!(diag.severity, Severity::Error))
                .min_by_key(|diag| diag.span.start)
            {
                diagnostic::report(diag, source);
            }
        }
    }
    Ok(())
}

pub fn run(mut session: Session) -> miette::Result<()> {
    let config = Config::builder()
        .history_ignore_space(true)
        .edit_mode(EditMode::Vi)
        .build();
    let mut rl = DefaultEditor::with_config(config).into_diagnostic()?;
    let pasted = Arc::new(AtomicBool::new(false));
    rl.bind_sequence(
        KeyEvent(KeyCode::BracketedPasteStart, Modifiers::NONE),
        EventHandler::Conditional(Box::new(Paste(pasted.clone()))),
    );
    let _ = rl.load_history("history.txt");
    print_banner();

    let mut buffer = String::new();
    loop {
        let prompt = if buffer.is_empty() { ">> " } else { ".. " };
        pasted.store(false, Ordering::Relaxed);
        let line = match rl.readline(prompt) {
            Ok(line) => line,
            Err(ReadlineError::Interrupted) if !buffer.is_empty() => {
                buffer.clear();
                continue;
            }
            Err(ReadlineError::Eof) => {
                if !buffer.is_empty() {
                    submit(&mut session, &buffer)?;
                }
                break;
            }
            Err(ReadlineError::Interrupted) => break,
            Err(error) => return Err(error).into_diagnostic(),
        };
        if pasted.load(Ordering::Relaxed) {
            rl.add_history_entry(line.as_str()).ok();
            submit(&mut session, &line)?;
            continue;
        }
        if line.trim().is_empty() && buffer.is_empty() {
            continue;
        }
        if !buffer.is_empty() {
            buffer.push('\n');
        }
        buffer.push_str(&line);
        if !line.trim().is_empty() && syntax::parser::needs_more_input(&buffer) {
            continue;
        }
        rl.add_history_entry(buffer.as_str()).ok();
        submit(&mut session, &buffer)?;
        buffer.clear();
    }
    rl.save_history("history.txt").ok();
    Ok(())
}
