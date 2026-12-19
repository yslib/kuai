use crate::attr::registry::AttributeRegistry;
use crate::context::Context;
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use crate::lowering;
use crate::symbol::SymbolTable;
use kuai_ir::opcode;
use std::sync::Arc;
use syntax::parser::Parser;

#[derive(Clone)]
pub struct Config {
    pub target_arch: &'static str,
    pub attr_registry: Arc<AttributeRegistry>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            target_arch: std::env::consts::ARCH,
            attr_registry: Arc::default(),
        }
    }
}

#[derive(Clone, Default)]
pub struct Compiler {
    pub config: Config,
}

impl Compiler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compile a standalone script without session globals. Both compilation
    /// modes return the final expression's value when it has no semicolon.
    pub fn compile(&self, source: &str) -> CompileResult<opcode::Program> {
        self.compile_inner(source, None)
    }

    /// Compile against the current symbols. The program can run in any session
    /// that provides the variables and external declarations it references.
    pub fn compile_in(
        &self,
        source: &str,
        symbols: &SymbolTable,
    ) -> CompileResult<opcode::Program> {
        self.compile_inner(source, Some(symbols))
    }

    fn compile_inner(
        &self,
        source: &str,
        symbols: Option<&SymbolTable>,
    ) -> CompileResult<opcode::Program> {
        let mut context = Context::new();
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
        let lowered = lowering::hir::lower_in(&ast, &context.interner, symbols);
        diagnostics.extend(lowered.diagnostics);
        let Some(hir) = lowered.output else {
            return CompileResult::err(diagnostics);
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
