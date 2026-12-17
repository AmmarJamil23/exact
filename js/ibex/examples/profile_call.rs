//! record one compiled app call locally. provider replies come only from the supplied
//! fixture, so measuring a purchase or message never performs the requested operation.

use exact_engine_api::{CallFailureKind, Reply};
use exact_js_api::EngineConfig;
use exact_js_ibex::IbexAppCarrier;
use exact_js_value::{from_json, PlanShapes};
use exact_plan::{Plan, Value};
use ibex_inspect::{Profiler, ProfilerConfig};
use ibex_vm::inspect_hooks::{JsBoundaryKind, NativeCallee, ProfilerSink, ResolvedFrame};
use ibex_vm::Vm;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::any::Any;
use std::cell::RefCell;
use std::io::{self, Read};
use std::path::Path;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    source: String,
    args: Vec<Json>,
    replies: Vec<Answer>,
    #[serde(default)]
    expect_failure: bool,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Answer {
    Return { operation: String, result: Json },
    Reject { operation: String, reject: bool },
}

fn check_outcome(answer: Reply, expect_failure: bool) -> Result<(), String> {
    match answer {
        Reply::Called(Ok(_)) if !expect_failure => Ok(()),
        Reply::Called(Ok(_)) => Err("expected the app call to fail, but it returned".into()),
        // only the stable diagnostic prefix is public. never include the detail or guest code.
        Reply::Called(Err(failure))
            if expect_failure
                && failure.kind == CallFailureKind::Unavailable
                && failure.message.starts_with("[js:runtime] ") =>
        {
            Ok(())
        }
        _ => Err("app call failed. check the bytecode and the fixture".into()),
    }
}

// the vm owns the sink and closes before the client reads the finished recording.
struct Recording(Rc<RefCell<Profiler>>);

impl ProfilerSink for Recording {
    fn on_js_boundary(&mut self, vm: &Vm, kind: JsBoundaryKind, now: Instant, fuel: u64) {
        self.0.borrow_mut().on_js_boundary(vm, kind, now, fuel);
    }
    fn on_native_enter(&mut self, vm: &Vm, callee: NativeCallee, now: Instant, fuel: u64) {
        self.0.borrow_mut().on_native_enter(vm, callee, now, fuel);
    }
    fn on_native_exit(&mut self, vm: &Vm, callee: NativeCallee, now: Instant, fuel: u64) {
        self.0.borrow_mut().on_native_exit(vm, callee, now, fuel);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

fn record(plan: Plan, bytecode: Vec<u8>, input: Fixture) -> Result<Json, String> {
    let Fixture {
        source,
        args,
        replies,
        expect_failure,
    } = input;
    let row = plan
        .sources
        .iter()
        .find(|s| plan.str(s.name) == source)
        .ok_or("choose a declared app function")?;
    if row.params.len as usize != args.len() {
        return Err("pass one argument per declared parameter".into());
    }
    let mut shapes = PlanShapes::new(&plan);
    let params = row
        .params
        .iter()
        .zip(args)
        .map(|(id, value)| from_json(&value, &shapes.shape(plan.source_param(id).ty)?))
        .collect::<Result<Vec<_>, String>>()?;
    let digest = format!("{:x}", Sha256::digest(&bytecode));
    let carrier = IbexAppCarrier::from_plan(plan.clone(), bytecode, EngineConfig::default())?;
    if !carrier.source_names().any(|name| name == source) {
        return Err("choose an app function implemented in typescript".into());
    }
    let options = ProfilerConfig {
        record_fuel: false,
        max_intervals: 8192,
        max_nodes: 8192,
        max_resolved_cache: 8192,
        ..ProfilerConfig::default()
    };
    let profiler = Rc::new(RefCell::new(Profiler::new(options, 0)));
    let mut thrown = None;
    let mut on_throw = |frames: &[ResolvedFrame]| {
        let sites: Vec<_> = frames
            .iter()
            .rev()
            .take(16)
            .filter(|f| f.source_file == "app.bundle.mjs" && f.line > 0 && f.col > 0)
            .map(|f| {
                json!({
                    "url": "app.bundle.mjs", "functionName": f.fn_name,
                    "lineNumber": f.line - 1, "columnNumber": f.col - 1,
                })
            })
            .collect();
        thrown = Some(sites);
    };
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let mut call = carrier.start_profiled_local_call(
        &source,
        &Value::list(params).to_bytes(),
        Box::new(Recording(profiler.clone())),
        &mut on_throw,
    );
    let mut replies = replies.into_iter();
    loop {
        if let Some(answer) = call.take_reply() {
            check_outcome(answer, expect_failure)?;
            if replies.next().is_some() {
                return Err("remove unused replies from the fixture".into());
            }
            break;
        }
        let requests = call.take_requests();
        if requests.is_empty() {
            return Err("app call stalled without a provider request".into());
        }
        for request in requests {
            let op = format!("{}#{}", request.package, request.operation);
            let result = match replies.next() {
                Some(Answer::Return { operation, result }) if operation == op => result,
                Some(Answer::Reject {
                    operation,
                    reject: true,
                }) if operation == op => {
                    call.complete_observed(
                        request.id,
                        Err("provider rejected the request".into()),
                        &mut on_throw,
                    )?;
                    continue;
                }
                _ => return Err(format!("supply a reply for {op} in request order")),
            };
            let module = plan
                .modules
                .iter()
                .find(|m| {
                    plan.str(m.package) == request.package
                        && plan.str(m.declared) == request.operation
                })
                .ok_or_else(|| format!("missing module declaration for {op}"))?;
            let shape = shapes.shape(plan.source(module.source).ty)?;
            let value =
                from_json(&result, &shape).map_err(|_| format!("match the return type of {op}"))?;
            call.complete_observed(request.id, Ok(value.to_bytes()), &mut on_throw)?;
        }
    }
    let mut profiler = Rc::try_unwrap(profiler)
        .map_err(|_| "profiler still in use")?
        .into_inner();
    let mut bytes = Vec::new();
    profiler
        .write_cpuprofile(&mut bytes)
        .map_err(|e| e.to_string())?;
    if profiler.dropped_intervals() != 0 || profiler.node_count() >= 8192 {
        return Err("record a shorter call to fit the profile limits".into());
    }
    let mut profile: Json = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    profile["exact"] = json!({
        "source": source, "bytecode_sha256": digest, "started_us": start.as_micros(),
        "failed": expect_failure
    });
    if let Some(sites) = thrown {
        profile["exact"]["throw_frames"] = json!(sites);
    }
    Ok(profile)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let [directory]: [String; 1] = std::env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: profile_call <build directory> <fixture.json")?;
    let dir = Path::new(&directory);
    let plan = Plan::decode(&std::fs::read(dir.join("app.plan"))?).map_err(|e| e.to_string())?;
    let bytecode = std::fs::read(dir.join("app.ibc"))?;
    const LIMIT: u64 = 1024 * 1024;
    let mut input = Vec::new();
    io::stdin().lock().take(LIMIT + 1).read_to_end(&mut input)?;
    if input.len() as u64 > LIMIT {
        return Err("keep the fixture under one mib".into());
    }
    let fixture = serde_json::from_slice(&input)?;
    serde_json::to_writer(io::stdout().lock(), &record(plan, bytecode, fixture)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_js_ibex_compile::compile_module;
    use exact_plan::{builder::PlanBuilder, TypeKind};

    fn app() -> (Plan, Vec<u8>) {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        b.source("run", &[num], num);
        let read = b.source("read", &[], num);
        b.module(
            read,
            ("fixture", "local/fixture"),
            "read",
            true,
            false,
            "",
            "",
            "",
        );
        let source = r#"
            let finish;
            function calculate(n) {
                let total = 0;
                for (let i = 0; i < n; i++) total = (total + i) % 257;
                return total;
            }
            export function run(id) {
                if (id < 0) {
                    const error = new Error("private failure data");
                    error.stack = "at private (app.bundle.mjs:900:1)";
                    throw error;
                }
                if (id === 0) return Promise.reject("private rejection");
                __exact_turn_host("local/fixture#read", "{}");
                return new Promise(resolve => { finish = resolve; });
            }
            export function __exactLocalPump() {
                const text = __exact_turn_host("poll", "");
                if (!text) return false;
                if (text.slice(2, 3) === "-") throw new Error("private provider failure");
                finish(calculate(Number(text.slice(3))));
                return true;
            }
        "#;
        (
            b.finish().unwrap(),
            compile_module("app.bundle.mjs", source).unwrap().bytes,
        )
    }

    #[test]
    fn a_recording_follows_its_call_and_ends_on_cancel() {
        let (plan, bytes) = app();
        let carrier = IbexAppCarrier::from_plan(plan, bytes, EngineConfig::default()).unwrap();
        let profiler = Rc::new(RefCell::new(Profiler::new(ProfilerConfig::default(), 0)));
        let input = Value::list(vec![Value::Number(42.)]).to_bytes();
        let mut first = carrier.start_profiled_local_call(
            "run",
            &input,
            Box::new(Recording(profiler.clone())),
            |_| panic!("unexpected throw"),
        );
        let request = first.take_requests().pop().unwrap();
        let before = profiler.borrow().total_fuel_recorded();
        assert!(before > 0);
        let mut other = carrier.start_local_call("run", &input);
        let second = other.take_requests().pop().unwrap();
        other
            .complete(second.id, Ok(Value::Number(100_000.).to_bytes()))
            .unwrap();
        assert!(matches!(other.take_reply(), Some(Reply::Called(Ok(_)))));
        assert_eq!(profiler.borrow().total_fuel_recorded(), before);
        first
            .complete(request.id, Ok(Value::Number(100_000.).to_bytes()))
            .unwrap();
        assert!(matches!(first.take_reply(), Some(Reply::Called(Ok(_)))));
        assert!(profiler.borrow().total_fuel_recorded() > before);
        assert_eq!(Rc::strong_count(&profiler), 1);
        let cancelled = carrier.start_profiled_local_call(
            "run",
            &input,
            Box::new(Recording(profiler.clone())),
            |_| panic!("unexpected throw"),
        );
        assert_eq!(Rc::strong_count(&profiler), 2);
        drop(cancelled);
        assert_eq!(Rc::strong_count(&profiler), 1);
    }

    #[test]
    fn fixture_must_match_the_plan_and_actual_requests() {
        let (plan, bytes) = app();
        let run = |replies| {
            record(
                plan.clone(),
                bytes.clone(),
                Fixture {
                    source: "run".into(),
                    args: vec![json!(8675309123456u64)],
                    replies,
                    expect_failure: false,
                },
            )
        };
        let reply = |n| Answer::Return {
            operation: "local/fixture#read".into(),
            result: n,
        };
        let output = run(vec![reply(json!(100_000))]).unwrap();
        assert_eq!(
            output["exact"]["bytecode_sha256"],
            format!("{:x}", Sha256::digest(&bytes))
        );
        assert!(output["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["callFrame"]["functionName"] == "calculate"));
        assert!(!output.to_string().contains("8675309123456"));
        assert!(run(vec![]).unwrap_err().contains("local/fixture#read"));
        assert!(run(vec![Answer::Return {
            operation: "local/fixture#write".into(),
            result: json!(0)
        }])
        .unwrap_err()
        .contains("request order"));
        assert!(run(vec![reply(json!("x"))])
            .unwrap_err()
            .contains("return type"));
        assert!(run(vec![reply(json!(0)), reply(json!(0))])
            .unwrap_err()
            .contains("unused"));
    }

    #[test]
    fn expected_failures_keep_the_recording_but_no_error_detail() {
        let (plan, bytes) = app();
        let run = |args, replies, expect| {
            let input = json!({
                "source": "run", "args": [args], "replies": replies, "expect_failure": expect,
            });
            let fixture = serde_json::from_value(input).map_err(|_| "invalid fixture")?;
            record(plan.clone(), bytes.clone(), fixture)
        };
        let rejected = json!([{"operation": "local/fixture#read", "reject": true}]);
        let answer = json!([{"operation": "local/fixture#read", "result": 100}]);
        for result in [run(-1, json!([]), true), run(1, rejected.clone(), true)] {
            let recording = result.unwrap();
            assert_eq!(recording["exact"]["failed"], true);
            assert!(!recording["exact"]["throw_frames"]
                .as_array()
                .unwrap()
                .is_empty());
            assert!(!recording.to_string().contains("private"));
        }
        assert!(run(1, answer.clone(), true)
            .unwrap_err()
            .contains("returned"));
        assert!(run(-1, answer, true).unwrap_err().contains("unused"));
        assert!(run(1, rejected, false).unwrap_err().contains("failed"));
        let rejected_promise = run(0, json!([]), true).unwrap();
        assert_eq!(rejected_promise["exact"]["throw_frames"], json!([]));
        assert!(!rejected_promise.to_string().contains("private"));
        let mixed = json!([{"operation": "local/fixture#read", "reject": true, "result": 1}]);
        assert!(run(1, mixed, true).unwrap_err().contains("invalid fixture"));
        let timeout = exact_js_api::RuntimeFault::TurnTimeout { timeout_ms: 1 };
        assert!(check_outcome(Reply::Called(Err(timeout.to_call_failure("run"))), true).is_err());
    }
}
