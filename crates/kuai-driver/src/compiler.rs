use crate::attr::registry::AttributeRegistry;
use crate::context::Context;
use crate::diagnostic::{CompileResult, Diagnostic, Severity};
use crate::lowering;
use crate::symbol::SymbolTable;
use kuai_ir::{hir, lir, mir, opcode};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use syntax::{ast, cst, pretty};

/// Text outputs shared by command-line and interactive clients.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emit {
    Cst,
    Ast,
    Hir,
    Mir,
    Lir,
    Bytecode,
}

impl Emit {
    const STAGES: &[(&str, Self)] = &[
        ("cst", Self::Cst),
        ("ast", Self::Ast),
        ("hir", Self::Hir),
        ("mir", Self::Mir),
        ("lir", Self::Lir),
        ("bytecode", Self::Bytecode),
    ];

    pub fn names() -> impl Iterator<Item = &'static str> {
        Self::STAGES.iter().map(|&(name, _)| name)
    }
}

impl std::str::FromStr for Emit {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::STAGES
            .iter()
            .find(|&&(name, _)| name == s)
            .map(|&(_, stage)| stage)
            .ok_or_else(|| {
                format!(
                    "unknown stage '{s}', expected {}",
                    Self::names().collect::<Vec<_>>().join(", ")
                )
            })
    }
}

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
        self.compile_inner(&cst::parse(source), None, Ok)
    }

    pub fn compile_mir(&self, source: &str) -> CompileResult<mir::Program> {
        self.compile_hir(source).map(lower_mir)
    }

    pub fn compile_lir(&self, source: &str) -> CompileResult<lir::Program> {
        self.compile_hir(source).map(lower_lir)
    }

    /// Compile a standalone script without session globals. Both compilation
    /// modes return the final expression's value when it has no semicolon.
    pub fn compile(&self, source: &str) -> CompileResult<opcode::Program> {
        self.compile_inner(&cst::parse(source), None, bytecode)
    }

    /// Compile against the current symbols. The program can run in any session
    /// that provides the variables and external declarations it references.
    pub fn compile_in(
        &self,
        source: &str,
        symbols: &SymbolTable,
    ) -> CompileResult<opcode::Program> {
        self.compile_inner(&cst::parse(source), Some(symbols), bytecode)
    }

    /// Inspect a script without running it.
    pub fn emit(&self, source: &str, stage: Emit) -> CompileResult<String> {
        self.emit_parsed(&cst::parse(source), stage)
    }

    /// Reuse an editor's parse, including its recovery diagnostics.
    pub fn emit_parsed(&self, parsed: &cst::Parse<'_>, stage: Emit) -> CompileResult<String> {
        let hir = || self.compile_inner(parsed, None, Ok);
        match stage {
            Emit::Cst => syntax_tree(parsed).map(|tree| pretty::print_cst(tree.root())),
            Emit::Ast => {
                let mut context = Context::new();
                ast(parsed, &mut context).map(|ast| {
                    let mut text = pretty::print_ast(&ast, &context.interner);
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text
                })
            }
            Emit::Hir => hir().map(|p| p.to_string()),
            Emit::Mir => hir().map(|p| lower_mir(p).to_string()),
            Emit::Lir => hir().map(|p| lower_lir(p).to_string()),
            Emit::Bytecode => self
                .compile_inner(parsed, None, bytecode)
                .map(|p| p.to_string()),
        }
    }

    fn compile_inner<T>(
        &self,
        parsed: &cst::Parse<'_>,
        symbols: Option<&SymbolTable>,
        finish: impl FnOnce(hir::Program) -> Result<T, String>,
    ) -> CompileResult<T> {
        let mut context = Context::new();
        let CompileResult {
            output,
            mut diagnostics,
        } = ast(parsed, &mut context);
        let Some(ast) = output else {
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

fn syntax_tree<'a>(parsed: &'a cst::Parse<'_>) -> CompileResult<&'a cst::Tree<'a>> {
    CompileResult {
        output: parsed.output.as_ref(),
        diagnostics: parsed
            .diagnostics
            .iter()
            .cloned()
            .map(Diagnostic::from)
            .collect(),
    }
}

fn ast(parsed: &cst::Parse<'_>, context: &mut Context) -> CompileResult<ast::Module> {
    let tree = syntax_tree(parsed);
    if tree.has_errors() {
        return CompileResult::err(tree.diagnostics);
    }
    tree.map(|tree| tree.lower(&mut context.interner))
}

fn lower_mir(hir: hir::Program) -> mir::Program {
    lowering::mir::lower(&hir)
}

fn lower_lir(hir: hir::Program) -> lir::Program {
    lowering::lir::lower(&lower_mir(hir))
}

fn bytecode(hir: hir::Program) -> Result<opcode::Program, String> {
    lowering::opcode::lower(&lower_lir(hir))
}
