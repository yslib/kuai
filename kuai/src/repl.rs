use crate::{diagnostic, display};
use kuai_session::{EvalError, Evaluation, Io, Session, Severity};
use miette::IntoDiagnostic;
use rustyline::error::ReadlineError;
use rustyline::{
    Cmd, ConditionalEventHandler, Config, DefaultEditor, EditMode, Event, EventContext,
    EventHandler, KeyCode, KeyEvent, Modifiers, Movement, RepeatCount,
};
use std::io::{self, IsTerminal};
use std::sync::{Arc, Mutex};

#[derive(Default)]
enum Input {
    #[default]
    Typed,
    Paste,
    Editor {
        left: String,
        right: String,
    },
    Exit,
}

#[derive(Clone, Default)]
struct Keys(Arc<Mutex<Input>>);

impl ConditionalEventHandler for Keys {
    fn handle(
        &self,
        event: &Event,
        _: RepeatCount,
        _: bool,
        ctx: &EventContext<'_>,
    ) -> Option<Cmd> {
        let mut input = self.0.lock().unwrap();
        match event.get(0)? {
            KeyEvent(KeyCode::Char('D'), Modifiers::CTRL) => {
                // Vi mode would otherwise submit a nonempty line on Ctrl-D.
                *input = Input::Exit;
                Some(Cmd::Interrupt)
            }
            KeyEvent(KeyCode::Char(']'), Modifiers::CTRL) => {
                // kuai.nvim sends Ctrl-] before its bracketed paste. Suspend
                // the draft before rustyline inserts or echoes any source.
                if ctx.line().is_empty() {
                    *input = Input::Paste;
                    return Some(Cmd::Noop);
                }
                let (left, right) = ctx.line().split_at(ctx.pos());
                *input = Input::Editor {
                    left: left.to_owned(),
                    right: right.to_owned(),
                };
                Some(Cmd::Kill(Movement::WholeBuffer))
            }
            KeyEvent(KeyCode::BracketedPasteStart, _) if ctx.line().is_empty() => {
                if matches!(*input, Input::Typed) {
                    *input = Input::Paste;
                }
                None
            }
            _ => None,
        }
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
    let keys = Keys::default();
    for key in [
        KeyEvent::ctrl('D'),
        KeyEvent::ctrl(']'),
        KeyEvent(KeyCode::BracketedPasteStart, Modifiers::NONE),
    ] {
        rl.bind_sequence(key, EventHandler::Conditional(Box::new(keys.clone())));
    }
    let interactive = io::stdin().is_terminal();
    if interactive {
        let _ = rl.load_history("history.txt");
        println!("Kuai {}", env!("CARGO_PKG_VERSION"));
    }

    // Keep the latest diagnostics so EOF can report them without re-evaluating.
    let mut pending: Option<(String, Evaluation)> = None;
    let mut draft: Option<(String, String)> = None;
    loop {
        let prompt = if !interactive {
            ""
        } else if pending.is_some() {
            ".. "
        } else {
            ">> "
        };
        let read = match draft.take() {
            Some((ref left, ref right)) => rl.readline_with_initial(prompt, (left, right)),
            None => rl.readline(prompt),
        };
        let input = std::mem::take(&mut *keys.0.lock().unwrap());
        let line = match read {
            Ok(line) => line,
            Err(ReadlineError::Interrupted) if matches!(input, Input::Exit) => break,
            Err(ReadlineError::Interrupted) => {
                pending = None;
                continue;
            }
            Err(ReadlineError::Eof) => {
                if let Some((source, evaluation)) = pending {
                    report(&source, evaluation)?;
                }
                break;
            }
            Err(error) => return Err(error).into_diagnostic(),
        };
        let pasted = matches!(input, Input::Paste | Input::Editor { .. });
        if let Input::Editor { left, right } = input {
            draft = Some((left, right));
        }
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
        if interactive {
            rl.add_history_entry(source.as_str()).ok();
        }
        report(&source, evaluation)?;
    }
    if interactive {
        rl.save_history("history.txt").ok();
    }
    Ok(())
}
