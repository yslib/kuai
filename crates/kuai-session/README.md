# kuai-session

Create one `Session` per REPL or connection. Pass the input, output and error
streams for each call. You can move a session between threads between calls.

```rust
use kuai_session::{Compiler, Io, Session, Value};
use std::io;

let compiler = Compiler::new();
let mut session = Session::new(compiler.clone());
let (mut input, mut output, mut error) = (io::empty(), Vec::new(), io::sink());
let mut io = Io::new(&mut input, &mut output, &mut error);

session.eval(r#"@extern("sys_print") func print(x: Any);"#, &mut io).result?;
session.eval("let x = 41;", &mut io).result?;
let interactive = compiler.compile_in("print(x);", session.symbols()).output.unwrap();
session.run(&interactive, &mut io)?;

let program = compiler.compile("let x = 7; return x;").output.unwrap();
assert_eq!(session.run(&program, &mut io)?, Value::Int(7));
assert_eq!(session.eval("return x;", &mut io).result?, Value::Int(41));
assert_eq!(output, b"41\n");
# Ok::<(), Box<dyn std::error::Error>>(())
```

- `eval` calls `compile_in` and then `run`. Inspect `evaluation.diagnostics` for
  errors and warnings. A compilation or binding failure leaves the session
  unchanged. A runtime error preserves earlier writes and output.
- `compile_in` resolves names using the supplied symbols. You can run the
  same program in another session. It checks required names and external
  signatures before execution and reads values from the target session.
- `Compiler::compile` creates a standalone program. Share it across sessions
  with `Session::run`. Script locals and interactive variables stay separate.
- Both `eval` and `run` return owned values on success. You can keep a
  `kuai_session::Value` after dropping the program and session.
- Use `Session::new(compiler).with_allowed_externals(&["sys_print"])` to limit
  external declarations by symbol. The default permits all available symbols.
  Session isolation does not provide an operating system sandbox.

## Sharing a vendor

Create one `Compute` per vendor in the host. Clone the handle for each session.

```rust
use kuai_session::{Compiler, Compute, Session, Vendor};

let compiler = Compiler::new();
let cpu = Compute::new(Vendor::Cpu);
let a = Session::new(compiler.clone()).with_compute(cpu.clone());
let b = Session::new(compiler).with_compute(cpu.clone());
```

The first vendor declaration or executed numeric operation initializes the
instance. A later call can retry a failed initialization. Each execution gets
its own call frame. If the host already owns a Kurt instance, pass a clone to
`Compute::from_instance`.
