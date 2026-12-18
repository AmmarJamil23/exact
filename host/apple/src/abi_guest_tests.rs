use super::*;
use exact_runner::HostedSource;

/// A guest app boots from its plan alone: no data, no executor, its tree laid out at the size it is given
#[test]
fn a_guest_boots_its_plan_with_no_data_or_executor() {
    let plan = contract::compile(
        "component App\n  state taps = 0\n  action tap\n    taps = taps + 1\n  view\n    button press=tap testId=\"b\"\n      text `Taps ${taps}`\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::<HostedSource<StorageModule>>::new();
    let len = bridge.input_write(&plan);
    let out = bridge.boot_guest([len, 0, 0], Hooks::none(), 320.0, 200.0);
    let batch: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(out as usize)).unwrap();
    assert!(batch["error"].is_null(), "{batch}");
    let kernel = bridge.host.as_ref().unwrap().runner().kernel();
    assert_eq!(kernel.find_by_test_id("b").len(), 1);
    assert!(bridge.executor.is_none());
}

/// Bytes that are no plan of this Exact, as an old message's plan after an update, are refused with the reason,
/// and nothing boots
#[test]
fn a_guest_refuses_bytes_that_are_no_plan_of_this_exact() {
    let mut bridge = Bridge::<HostedSource<StorageModule>>::new();
    let len = bridge.input_write(b"not a plan");
    let out = bridge.boot_guest([len, 0, 0], Hooks::none(), 320.0, 200.0);
    let batch: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(out as usize)).unwrap();
    assert!(
        batch["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("boot:")),
        "{batch}"
    );
    assert!(bridge.host.is_none());
}

/// A module receipt with no bytecode is a guest whose TypeScript did not arrive: refused, not run as Contract alone
#[test]
fn a_guest_refuses_a_module_receipt_without_its_bytecode() {
    let plan = contract::compile("component App\n  view\n    text \"Hi\"\n")
        .unwrap()
        .encode();
    let receipt = br#"{"abi":1}"#;
    let mut bridge = Bridge::<HostedSource<StorageModule>>::new();
    bridge.input_write(&[plan.as_slice(), receipt].concat());
    let out = bridge.boot_guest([plan.len(), receipt.len(), 0], Hooks::none(), 320.0, 200.0);
    let batch: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(out as usize)).unwrap();
    assert!(
        batch["error"]
            .as_str()
            .is_some_and(|e| e.contains("receipt with no bytecode")),
        "{batch}"
    );
    assert!(bridge.host.is_none());
}

const ASKS_ITS_PAGE: &str = "shape Hello\n  text: string\n\nsource hello(n: number) as shape Hello\n  url \"https://api.example.com/hello?n={n}\"\n\ncomponent App\n  resource greeting = hello(1) as shape Hello\n  view\n    text `${greeting.text}` testId=\"t\"\n";

/// A guest's boot with `source`, and the capability calls its first batch carries
fn boot_asking(source: &str) -> (Bridge<HostedSource<StorageModule>>, Vec<serde_json::Value>) {
    let plan = contract::compile(source).unwrap().encode();
    let mut bridge = Bridge::<HostedSource<StorageModule>>::new();
    let len = bridge.input_write(&plan);
    let out = bridge.boot_guest([len, 0, 0], Hooks::none(), 320.0, 200.0);
    let batch: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(out as usize)).unwrap();
    assert!(batch["error"].is_null(), "{batch}");
    let calls = batch["ops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|op| op["op"] == "guestCall")
        .cloned()
        .collect();
    (bridge, calls)
}

/// The guest's `greeting`: its one field
fn greeting(bridge: &Bridge<HostedSource<StorageModule>>) -> Option<String> {
    match bridge
        .host
        .as_ref()
        .unwrap()
        .runner()
        .resource("greeting")?
    {
        exact_plan::Value::Record(fields) => {
            fields.first().and_then(|f| f.as_str()).map(str::to_owned)
        }
        _ => None,
    }
}

fn failure(bridge: &Bridge<HostedSource<StorageModule>>) -> Option<String> {
    let runner = bridge.host.as_ref().unwrap().runner();
    runner
        .failed_resources()
        .into_iter()
        .find(|(name, _)| *name == "greeting")
        .map(|(_, why)| why.to_owned())
}

/// A guest's request leaves it whole, as a call of its page's `fetch` capability, and what the page
/// answers is the guest's response (LLP 1217 D2)
#[test]
fn a_guests_request_is_a_capability_call_its_page_answers() {
    let (mut bridge, calls) = boot_asking(ASKS_ITS_PAGE);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let call = &calls[0]["call"];
    assert_eq!(call["capability"], "fetch");
    assert_eq!(call["request"]["method"], "GET");
    assert_eq!(call["request"]["url"], "https://api.example.com/hello?n=1");
    let ticket = calls[0]["ticket"].as_u64().unwrap();
    let answer = br#"{"status":200,"headers":{"content-type":"application/json"},"body":"{\"text\":\"from the page\"}"}"#;
    let len = bridge.input_write(answer);
    bridge.fulfill_surface(ticket, 9, len, 1.0);
    assert_eq!(greeting(&bridge).as_deref(), Some("from the page"));
    assert!(failure(&bridge).is_none());
}

/// A page's answer a guest cannot take, and a refusal, fail the guest's request with the reason: a status
/// outside 200 to 599, a body or a header that is not text, a header name that is no token, a header
/// value with a line break or a character beyond Latin-1
#[test]
fn a_capability_answer_the_guest_cannot_take_fails_its_request() {
    for (kind, answer) in [
        (9, &br#"{"status":0,"body":"x"}"#[..]),
        (9, &br#"{"status":200,"body":{"ok":true}}"#[..]),
        (9, &br#"{"status":200,"headers":"bad"}"#[..]),
        (9, &br#"{"status":200,"headers":{"x-n":42}}"#[..]),
        (9, &br#"{"status":200,"headers":[["x","a\r\nb"]]}"#[..]),
        (9, &br#"{"status":200,"headers":[["bad name","x"]]}"#[..]),
        (9, &br#"{"status":200,"headers":{"x":"\u2713"}}"#[..]),
        (9, &br#"{"status":"ok"}"#[..]),
        (2, &b"its page passed this app no fetch capability"[..]),
    ] {
        let (mut bridge, calls) = boot_asking(ASKS_ITS_PAGE);
        let ticket = calls[0]["ticket"].as_u64().unwrap();
        let len = bridge.input_write(answer);
        bridge.fulfill_surface(ticket, kind, len, 1.0);
        assert!(failure(&bridge).is_some(), "kind {kind}");
    }
}

/// A request no capability carries, such as a long poll, is refused in the guest: nothing leaves it
#[test]
fn a_request_no_capability_carries_is_refused_in_the_guest() {
    let request = exact_runner::Request {
        stream: true,
        ..exact_runner::Request::get("https://api.example.com/feed")
    };
    let why = crate::abi::guest::capability_call(&request).unwrap_err();
    assert!(why.contains("through its page's capabilities"), "{why}");
    let deadline = exact_runner::Request {
        timeout_ms: Some(1000),
        ..exact_runner::Request::get("https://api.example.com/feed")
    };
    assert!(crate::abi::guest::capability_call(&deadline).is_err());
    assert!(
        crate::abi::guest::capability_call(&exact_runner::Request::get(
            "HTTPS://api.example.com/a"
        ))
        .is_ok()
    );
    let file = exact_runner::Request::get("app:/data/notes.txt");
    assert!(crate::abi::guest::capability_call(&file).is_err());
}
