use crate::context::Context;
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use crate::lowering;
use crate::session::Session;
use kuai_ir::opcode;
use syntax::parser::Parser;

#[derive(Clone, Copy, Default)]
pub struct Compiler;

impl Compiler {
    pub fn new() -> Self {
        Self
    }

    /// Compile a standalone scalar script. Session-level extensions are deferred.
    pub fn compile(
        &self,
        _session: &Session,
        context: &mut Context,
        source: &str,
    ) -> CompileResult<opcode::Program> {
        let parsed = Parser::new(source, &mut context.interner).parse();
        let mut diagnostics: Vec<Diagnostic> = parsed
            .diagnostics
            .into_iter()
            .map(Diagnostic::from)
            .collect();
        if diagnostics
            .iter()
            .any(|diagnostic| matches!(diagnostic.severity, Severity::Error))
        {
            return CompileResult::err(diagnostics);
        }
        let Some(ast) = parsed.output else {
            return CompileResult::err(diagnostics);
        };
        let hir = match lowering::hir::lower(&ast, &context.interner) {
            Ok(hir) => hir,
            Err(error) => {
                diagnostics.push(error);
                return CompileResult::err(diagnostics);
            }
        };
        let mir = lowering::mir::lower(&hir);
        let lir = lowering::lir::lower(&mir);
        match lowering::opcode::lower(&lir) {
            Ok(program) => CompileResult::with_diagnostics(program, diagnostics),
            Err(message) => {
                diagnostics.push(Diagnostic::error(Severity::Error, ast.span, message));
                CompileResult::err(diagnostics)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attr::registry::AttributeRegistry;
    use crate::session::TargetArch;
    use kuai_ir::Value;
    use std::sync::Arc;

    fn run(source: &str) -> (Value, String) {
        let session = Session {
            target_arch: TargetArch::X86_64,
            attr_registry: Arc::new(AttributeRegistry::new()),
        };
        let compiled = Compiler::new().compile(&session, &mut Context::new(), source);
        assert!(compiled.is_ok(), "{:?}", compiled.diagnostics);
        let mut output = Vec::new();
        let value = kuai_executor::execute(&compiled.output.unwrap(), &mut output).unwrap();
        (value, String::from_utf8(output).unwrap())
    }

    #[test]
    fn mutable_locals_are_read_at_each_evaluation() {
        assert_eq!(
            run("let a=2; let b=3; let s=a+b; print(s*s); s=7; return s*s;"),
            (Value::Int(49), "25\n".into())
        );
        assert_eq!(run("let x=1; let y=x; x=2; return y;").0, Value::Int(1));
    }

    #[test]
    fn nested_control_flow_preserves_loop_targets_and_bound_values() {
        assert_eq!(
            run("
            let end=4; let stride=1; let total=0;
            for i in 0..end step stride {
                end=0; stride=0;
                if i==1 { continue; }
                for j in 3..0 step -1 {
                    if j==2 { break; }
                    total=total+i+j;
                }
            }
            if total==14 { print(total); } else { return 0; }
            return total;
        "),
            (Value::Int(14), "14\n".into())
        );
    }

    #[test]
    fn block_shadowing_and_early_returns_preserve_scope() {
        assert_eq!(
            run("let x=3; if true { let x=7; print(x); } return x;"),
            (Value::Int(3), "7\n".into())
        );
        assert_eq!(
            run("for i in 0..10 { if i==2 { return i; } } return 0;").0,
            Value::Int(2)
        );
    }
}
