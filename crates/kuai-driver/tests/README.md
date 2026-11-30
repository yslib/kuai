# HIR integration cases

Run `cargo test -p driver --test hir_test` from the repository root.

Each `.ku` file is parsed and lowered to HIR:

- `cases/pass/`: no semantic diagnostics and a completed HIR.
- `cases/fail/`: semantic errors, checked against diagnostic snapshots.
- `cases/unsupported/`: preserved examples using constructs not supported by HIR
  yet; their rejection diagnostics are also checked against snapshots.

The original `kuai-sema` source cases are preserved unchanged. These tests cover
HIR construction, not execution or runtime type checks.

Add a `.ku` file to the appropriate directory; the test discovers it automatically.
Review new or changed snapshots with `cargo insta review`.
