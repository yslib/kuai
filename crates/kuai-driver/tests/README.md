# Driver tests

Add semantic cases to [check](../../../kuai-test/corpus/cases/check/).
Use [IR cases](../../../kuai-test/corpus/cases/ir/) to check generated code
and tensor payloads. Both suites follow the [shared snapshot conventions](../../../kuai-test/README.md).

```sh
cargo test -p driver --test hir_test
cargo test -p kuaic --test emit
```
