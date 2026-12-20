//! An app's `exact:http` import, bound under the `net.fetch` lines its bytecode carries.
use exact_js_api::{CompiledModule, EngineConfig};
use exact_js_ibex::capsec_carriers::{HttpRequest, HttpResponse, HttpTransport};
use exact_js_ibex::IbexAppCarrier;
use exact_plan::builder::PlanBuilder;
use exact_plan::{TypeKind, Value};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Recorded(Mutex<Vec<String>>);

impl HttpTransport for Recorded {
    fn resolve_ips(&self, _: &str) -> Result<Vec<IpAddr>, String> {
        Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
    }
    fn send_hop(
        &self,
        req: &HttpRequest,
        _: IpAddr,
    ) -> Result<HttpResponse<Box<dyn std::io::Read>>, String> {
        self.0.lock().unwrap().push(req.url.clone());
        Ok(HttpResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: Box::new(std::io::Cursor::new(b"hello".to_vec())),
        })
    }
}

fn carrier(grants: &[&str]) -> (IbexAppCarrier, Arc<Recorded>) {
    let mut b = PlanBuilder::new(0, 0);
    let text = b.primitive(TypeKind::String);
    b.source("load", &[text], text);
    let plan = b.finish().unwrap();
    let source = r#"import { fetch } from "exact:http";
function load(url) {
    try { return fetch(url); } catch (e) { return "refused:" + e.reason; }
}
export { load };"#;
    let bindings = [("load".to_owned(), "load".to_owned())];
    let range = source.rfind("export { load };").unwrap()..source.len();
    let input =
        exact_js_ibex_compile::BundleInput::admit(source, range.clone(), &bindings).unwrap();
    let module =
        exact_js_ibex_compile::compile_bundle("app.bundle.mjs", &input, Some(range), true).unwrap();
    let lines: Vec<String> = grants.iter().map(|g| g.to_string()).collect();
    let bytes = CompiledModule { ..module }.with_fetch_grants(&lines).bytes;
    let transport = Arc::new(Recorded::default());
    let carrier = IbexAppCarrier::from_plan(plan, bytes, EngineConfig::default())
        .unwrap()
        .with_http_transport(transport.clone())
        .unwrap();
    (carrier, transport)
}

fn load(carrier: &mut IbexAppCarrier, url: &str) -> String {
    let args = Value::list(vec![Value::str(url)]).to_bytes();
    let (reply, _) = carrier.invoke_bytes("load", &args).unwrap();
    Value::from_bytes(&reply)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_granted_origin_is_fetched_and_any_other_is_refused_before_a_request() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    assert_eq!(
        load(&mut carrier, "https://api.example.test/items"),
        "hello"
    );
    assert_eq!(
        load(&mut carrier, "https://other.example.test/items"),
        "refused:outside_grant"
    );
    assert_eq!(
        *transport.0.lock().unwrap(),
        ["https://api.example.test/items"]
    );
}

/// Without `net.fetch` lines the module cannot load at all, so no request goes out.
#[test]
fn a_module_without_fetch_grants_has_no_http_capability() {
    let (mut carrier, transport) = carrier(&[]);
    let args = Value::list(vec![Value::str("https://api.example.test/items")]).to_bytes();
    let err = carrier.invoke_bytes("load", &args).unwrap_err().to_string();
    assert!(err.contains("fetch"), "{err}");
    assert!(transport.0.lock().unwrap().is_empty());
}
