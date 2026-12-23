# kuaic

Check a script or inspect one compiler stage without executing it.

```sh
kuaic --check example.ku
kuaic --emit=cst example.ku
echo '1 + 2 * 3' | kuaic --emit=hir -
```

| Stage | Output |
| --- | --- |
| `cst` | Grammar nodes, comments and non-whitespace tokens with half-open UTF-8 byte ranges |
| `ast` | A single `(module …)` S-expression before name resolution |
| `hir` | Resolved expressions and structured control flow |
| `mir` | Registers and basic blocks |
| `lir` | Linear instructions with symbolic labels |
| `bytecode` | Instructions with numeric jump targets |

Diagnostics go to stderr. Syntax errors return a nonzero status.
`--emit=cst` still writes the recovered tree to stdout.
