# Contract reference

The front end is copied from exact2 commit `9d95ed765` (LLP 1177 §3).
`copied/contract.toml` records its sources, behavioral checks and warm measurements.

Run `cargo test --locked -p contract --test all behavior::` for the behavior suite.
Its 35 corpus tests compile plans, round-trip the codec, then check runner observations:
state, rendered properties, events, resources, mutations and timers. The
rejection test checks all 245 cases in `contract/corpus/rejects.txt` against
their diagnostic ids. Compatibility is judged by observed behavior.

Run the whole compiler suite with
`cargo test --locked -p contract --no-fail-fast`. The parser, type checker,
analyzer and lowerer also have independent Cargo suites. The copy inventory
assigns each check to the gate or hourly lane from its measured warm duration.

`reference/` holds the function-rule table, embedded recipe text, starter
Contract examples and operation-help text. Binary, module-view and snapshot
fixtures live under `contract/tests/reference/`; Forma and data keep their
fixtures beside their own tests.

Compile hello and Caltrain from the repository root:

```sh
cargo run --locked -p contract -- build apps/hello/app.contract -o target/hello.plan
cargo run --locked -p contract -- build apps/caltrain/app.contract -o target/caltrain.plan
```

Both apps use Rust data sources. The ambient TypeScript checker, package-specific
integration suites, editor grammar checks and host drives return with their
feature inputs. Self-contained compiler and design-tool tests remain runnable.
