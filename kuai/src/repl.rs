use crate::{diagnostic, display};
use kuai_session::{EvalError, Evaluation, Io, Session, Severity};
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

fn report(source: &str, evaluation: Evaluation) -> miette::Result<()> {
    match evaluation.result {
        Ok(value) => display(value)?,
        Err(EvalError::Runtime(error)) => eprintln!("{:?}", miette::miette!("{error}")),
        Err(EvalError::Compile | EvalError::Incomplete) => {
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

    // Keep the latest diagnostics so EOF can report them without re-evaluating.
    let mut pending: Option<(String, Evaluation)> = None;
    loop {
        let prompt = if pending.is_some() { ".. " } else { ">> " };
        pasted.store(false, Ordering::Relaxed);
        let line = match rl.readline(prompt) {
            Ok(line) => line,
            Err(ReadlineError::Interrupted) if pending.is_some() => {
                pending = None;
                continue;
            }
            Err(ReadlineError::Eof) => {
                if let Some((source, evaluation)) = pending {
                    report(&source, evaluation)?;
                }
                break;
            }
            Err(ReadlineError::Interrupted) => break,
            Err(error) => return Err(error).into_diagnostic(),
        };
        let pasted = pasted.load(Ordering::Relaxed);
        let source = if pasted {
            line
        } else if let Some((mut buffer, _)) = pending.take() {
            buffer.push('\n');
            buffer.push_str(&line);
            buffer
        } else if line.trim().is_empty() {
            continue;
        } else {
            line
        };
        let evaluation = session.eval(
            &source,
            &mut Io::new(&mut io::stdin(), &mut io::stdout(), &mut io::stderr()),
        );
        if !pasted && matches!(evaluation.result, Err(EvalError::Incomplete)) {
            pending = Some((source, evaluation));
            continue;
        }
        rl.add_history_entry(source.as_str()).ok();
        report(&source, evaluation)?;
    }
    rl.save_history("history.txt").ok();
    Ok(())
}
