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
