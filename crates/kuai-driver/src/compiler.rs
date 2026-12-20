use crate::attr::registry::AttributeRegistry;
use crate::context::Context;
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use crate::lowering;
use crate::symbol::SymbolTable;
use kuai_ir::{hir, mir, opcode};
use std::io;
use std::path::{Path, PathBuf};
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

    /// Installed tools use their own prefix. Cargo builds use the checkout
    /// containing this crate, independently of Cargo's target directory.
    pub fn library_root() -> io::Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let root = match exe.parent() {
            Some(bin) if bin.ends_with("bin") => bin.parent().map(|prefix| prefix.join("lib/kuai")),
            _ => Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(2)
                .map(|repo| repo.join("lib")),
        };
        root.filter(|dir| dir.join("std").is_dir()).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("standard library not found for {}", exe.display()),
            )
        })
    }

    /// Parse and resolve a standalone script, stopping before control-flow lowering.
    pub fn compile_hir(&self, source: &str) -> CompileResult<hir::Program> {
        self.compile_inner(source, None, Ok)
    }

    pub fn compile_mir(&self, source: &str) -> CompileResult<mir::Program> {
        self.compile_hir(source)
            .map(|hir| lowering::mir::lower(&hir))
    }

    /// Compile a standalone script without session globals. Both compilation
    /// modes return the final expression's value when it has no semicolon.
    pub fn compile(&self, source: &str) -> CompileResult<opcode::Program> {
        self.compile_inner(source, None, bytecode)
    }

    /// Compile against the current symbols. The program can run in any session
    /// that provides the variables and external declarations it references.
    pub fn compile_in(
        &self,
        source: &str,
        symbols: &SymbolTable,
    ) -> CompileResult<opcode::Program> {
        self.compile_inner(source, Some(symbols), bytecode)
    }

    fn compile_inner<T>(
        &self,
        source: &str,
        symbols: Option<&SymbolTable>,
        finish: impl FnOnce(hir::Program) -> Result<T, String>,
    ) -> CompileResult<T> {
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
        match finish(hir) {
            Ok(program) => CompileResult::with_diagnostics(program, diagnostics),
            Err(message) => {
                diagnostics.push(Diagnostic::error(Severity::Error, ast.span, message));
                CompileResult::err(diagnostics)
            }
        }
    }
}

fn bytecode(hir: hir::Program) -> Result<opcode::Program, String> {
    let mir = lowering::mir::lower(&hir);
    let lir = lowering::lir::lower(&mir);
    lowering::opcode::lower(&lir)
}
