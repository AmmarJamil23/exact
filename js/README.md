- Exact 3 runs TypeScript and JavaScript app logic on `ibex3` behind `js/api` (`js/ibex`, `js/ibex-compile`, `js/ts-build`, `js/admit`, `js/value`, `js/intl*`, LLP 1208).
- The standalone `js/test262` harness runs Test262 against `ibex3` (`cargo run --manifest-path js/test262/Cargo.toml --release --bin test262-ibex3 -- run`).
- The earlier LLP 1189 custom VM prototype (`js/vm`, `js/builtins`, `js/syntax`, `js/compile`, `js/bridge`, `js/conformance`, `js/bench`) and the W3 interim QuickJS-NG engine (`js/runtime`) were retired; the pinned SDK matrix fixtures live in `js/ibex/sdk-matrix/`.

## Profile one TypeScript call locally

Use the `app.plan` and `app.ibc` from the same native build. From the repository
root, run the [development example](ibex/examples/profile_call.rs) with a
fixture on standard input. Here `load` accepts one number, waits for the
result of `read`, then returns.

```sh
cargo run --locked -p exact-js-ibex --example profile_call -- "$build" > call.cpuprofile <<'EOF'
{
  "source": "load",
  "args": [5],
  "replies": [{"operation": "local/meter#read", "result": "ready"}]
}
EOF
```

Supply replies in request order. The example checks their names and types
against the compiled plan and rejects missing or unused replies. It runs
the app bytecode on this machine without invoking native providers. Open the
private CPU profile in a compatible viewer. Times cover execution of the
function and its continuations, excluding module preparation and waits
for provider replies. The profiler is a development dependency.

Replace `"result": "ready"` with `"reject": true` to simulate a rejected
provider call. If the app does not recover, add `"expect_failure": true`
beside `"source"`. This records a runtime error, including a rejected promise
or a result that failed conversion. The recording keeps an `exact.failed`
flag and omits the failure detail. For an exception, `exact.throw_frames`
holds the VM's positions in the bundle, innermost first. The list can be
empty, for example after a rejected promise with no throw. The runner
ignores writable `.stack` text. An unexpected success, missing reply,
invalid bytecode or exhausted budget still stops the run.
