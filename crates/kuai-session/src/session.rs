use crate::globals::Globals;
use crate::{Compiler, Compute, Diagnostic, Io, Program, RuntimeError, Value, Vendor};
use driver::symbol::{Symbol, SymbolTable};
use kuai_executor::runtime::{Resources, Runtime};
use kuai_ir::global::Import;
use std::fmt;

/// Diagnostics cover the entire submission, including warnings on success.
#[derive(Debug)]
pub struct Evaluation {
    pub diagnostics: Vec<Diagnostic>,
    pub result: Result<Value, EvalError>,
}

#[derive(Debug)]
pub enum EvalError {
    /// The parser needs more input. A host with a complete submission
    /// can report the diagnostics immediately.
    Incomplete,
    /// Details are in the evaluation's diagnostics.
    Compile,
    Runtime(RuntimeError),
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Incomplete => f.write_str("incomplete input"),
            Self::Compile => f.write_str("compilation failed"),
            Self::Runtime(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EvalError {}

/// A single host-owned execution environment. No borrowed IO survives a call.
pub struct Session {
    compiler: Compiler,
    symbols: SymbolTable,
    globals: Globals,
    resources: Resources,
    compute: Option<Compute>,
}

impl Session {
    pub fn new(compiler: Compiler) -> Self {
        Self {
            compiler,
            symbols: SymbolTable::default(),
            globals: Globals::default(),
            resources: Resources::default(),
            compute: None,
        }
    }

    /// Select a vendor for a single session. Use with_compute to share it.
    pub fn with_vendor(self, vendor: Vendor) -> Self {
        self.with_compute(Compute::new(vendor))
    }

    pub fn with_compute(mut self, compute: Compute) -> Self {
        self.compute = Some(compute);
        self
    }

    /// Restrict calls to the listed intrinsic IDs and external symbols, regardless
    /// of script aliases. By default all available implementations are allowed.
    pub fn with_allowed_externals(mut self, symbols: &[&str]) -> Self {
        self.resources.restrict_externals(symbols);
        self
    }

    /// Names and signatures available to Compiler::compile_in.
    pub fn symbols(&self) -> &SymbolTable {
        &self.symbols
    }

    fn check_symbols(&self, program: &Program) -> Result<(), String> {
        for import in &program.imports {
            match import {
                Import::Variable(id) => {
                    let name = program.globals.get(*id).ok_or("invalid global index")?;
                    if !self.globals.values.contains_key(name) {
                        return Err(format!("undefined variable '{name}'"));
                    }
                }
                Import::External { name, function } => {
                    let expected = program
                        .functions
                        .get(*function)
                        .ok_or("invalid function index")?;
                    match self.symbols.lookup(name) {
                        Some(Symbol::External(actual)) if actual == expected => {}
                        None => return Err(format!("undefined function '{name}'")),
                        _ => return Err(format!("conflicting declaration '{name}'")),
                    }
                }
            }
        }
        for (name, id) in &program.declarations {
            let declaration = program.functions.get(*id).ok_or("invalid function index")?;
            if let Some(old) = self.symbols.lookup(name)
                && !matches!(old, Symbol::External(previous) if previous == declaration)
            {
                return Err(format!("conflicting declaration '{name}'"));
            }
        }
        for name in program.globals.iter() {
            if matches!(self.symbols.lookup(name), Some(Symbol::External(_))) {
                return Err(format!("conflicting declaration '{name}'"));
            }
        }
        Ok(())
    }

    /// Standalone programs use locals. Interactive programs use this session's
    /// globals, with all imports checked before the first instruction.
    pub fn run(&mut self, program: &Program, io: &mut Io<'_>) -> Result<Value, RuntimeError> {
        self.check_symbols(program)
            .map_err(|message| RuntimeError { pc: 0, message })?;
        let mut runtime = Runtime::new(&mut self.resources, io);
        if let Some(compute) = &self.compute {
            runtime = runtime.with_compute(compute.clone());
        }
        let result =
            kuai_executor::execute_in(program, &mut runtime, &mut self.globals.values, || {
                for (name, id) in &program.declarations {
                    self.symbols.insert(
                        name.clone(),
                        Symbol::External(program.functions[*id].clone()),
                    );
                }
            });
        // An early return or runtime error can leave some initializers unexecuted.
        for name in program.globals.iter() {
            if self.symbols.lookup(name).is_none() && self.globals.values.contains_key(name) {
                self.symbols.insert(name.clone(), Symbol::Variable);
            }
        }
        result
    }

    /// Compile and run one interactive submission. Incomplete input has no
    /// side effects and can be resubmitted with additional source.
    pub fn eval(&mut self, source: &str, io: &mut Io<'_>) -> Evaluation {
        let compiled = self.compiler.compile_in(source, &self.symbols);
        let result = match compiled.output {
            Some(program) => self.run(&program, io).map_err(EvalError::Runtime),
            None if compiled.needs_more_input() => Err(EvalError::Incomplete),
            None => Err(EvalError::Compile),
        };
        Evaluation {
            diagnostics: compiled.diagnostics,
            result,
        }
    }
}
