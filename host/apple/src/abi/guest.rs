use super::*;
use exact_runner::{HostedSource, Request, Response};

/// The most a guest's capability call carries each way, request body or response body: JSON
/// through two engines, which hold 16 MB (a guest's) and 64 MB (its page's)
const MAX_CAPABILITY_BODY: usize = 1 << 20;

impl<D: DataSource> Bridge<HostedSource<D>> {
    /// A guest app's boot, an app a page hosts: from the input buffer, its plan, then its module
    /// receipt and bytecode (`lens`, the last two empty for a Contract app), with no store, secrets, delivery,
    /// executor or presence. It keeps what a page needs: controls, native timers, the live clock and fonts. A plan or
    /// module this Exact cannot run is refused, with the reason in the batch's error (LLP 1217 G1, G8).
    pub fn boot_guest(&mut self, lens: [usize; 3], hooks: Hooks, width: f32, height: f32) -> u32 {
        let [plan, receipt, logic] = lens;
        let Some(input) = plan
            .checked_add(receipt)
            .and_then(|n| n.checked_add(logic))
            .and_then(|n| self.input.get(..n))
        else {
            return self.refuse("guest plan truncated");
        };
        let (bytes, module) = input.split_at(plan);
        let (receipt, logic) = module.split_at(receipt);
        let data = match guest_source(bytes, receipt, logic) {
            Ok(source) => HostedSource::Guest(source),
            Err(e) => return self.refuse(&e),
        };
        let bytes = bytes.to_vec();
        let (measurer, renewed_measures) = self.measurer(&hooks);
        let fonts = self.fonts;
        let fonts_ctx = self.fonts_ctx;
        let control_text = self.control_text;
        let native_timers = self.native_timers;
        let wall = self.live_clock;
        let ctx = hooks.ctx;
        let canvas_text = hooks.canvas_text;
        self.links.io = None;
        let links = self.links.clone();
        let launch = self.launch_facts.clone();
        let result = exact_runner::time::launching_with(launch, || {
            Host::boot_stored_after_decode_mode(
                PlanBytes::Copied(&bytes),
                data,
                measurer,
                self.launch_layout.clone(),
                self.boot_viewport(width, height),
                None,
                Vec::new(),
                None,
                None,
                None,
                None,
                "/",
                self.start_on_frame,
                None,
                None,
                None,
                links,
                fonts.map(|callback| (callback, fonts_ctx)),
                None,
                move |runner| {
                    // The app-wide state of the modules its plan declares is its own, not the
                    // app's, which other sessions share (LLP 1217 G3)
                    runner.share_app_state(Default::default());
                    if native_timers {
                        runner.use_native_timers(true);
                        runner.set_live_clock(wall.map(preferences::sampler));
                    }
                    if let Some(callback) = fonts {
                        let stacks = runner.runtime_font_stacks();
                        install_fonts(runner.plan(), &stacks, callback, fonts_ctx);
                    }
                    // A guest's module is loaded at boot, so its first canvas frame is drawn now: it measures its
                    // text as its later frames do, not by estimate
                    if let Some(f) = canvas_text {
                        runner.set_canvas_text(std::sync::Arc::new(
                            crate::canvas_text::CallbackText::new(f, ctx),
                        ));
                    }
                    control_text::prepare(runner, control_text, ctx)
                },
            )
        });
        match result {
            Ok((mut host, batch)) => {
                host.renewed_measures = Some(renewed_measures);
                self.listen_without_io(&mut host, &hooks);
                self.presenter_hooks(&mut host, &hooks);
                self.wake = hooks.wake.map(|w| (w, hooks.wake_ctx));
                self.executor = None;
                self.guest = true;
                let batch = self.replace_host(host, batch);
                self.launch_layout.clear_geometry();
                self.parked.clear();
                self.emit(batch)
            }
            Err(e) => self.refuse(&format!("boot: {e:?}")),
        }
    }
}

/// A guest's source: `()` for a Contract app, else its TypeScript, admitted, bound to its plan and loaded now, so a
/// module that cannot run refuses the boot and the page shows the app's title in its place
fn guest_source(plan: &[u8], receipt: &[u8], logic: &[u8]) -> Result<Box<dyn DataSource>, String> {
    if logic.is_empty() {
        return match receipt.is_empty() {
            true => Ok(Box::new(())),
            false => Err("guest logic: a module receipt with no bytecode".into()),
        };
    }
    let make = exact_runner::GUEST_LOGIC
        .get()
        .ok_or("this app links no TypeScript, so it runs no guest's")?;
    let receipt = std::str::from_utf8(receipt).map_err(|_| "guest module receipt is not UTF-8")?;
    let mut source =
        make(plan, receipt, logic.to_vec()).map_err(|e| format!("guest logic: {e:?}"))?;
    source.bind(&exact_plan::Plan::decode(plan).map_err(|e| format!("boot: {e:?}"))?);
    source
        .activate()
        .map_err(|e| format!("guest logic: {e:?}"))?;
    Ok(source)
}

/// A guest's request as a call of its page's `fetch` capability (LLP 1217 D2): the whole request,
/// one buffered HTTP(S) exchange with a text body, or why the guest cannot make it
pub(super) fn capability_call(r: &Request) -> Result<String, String> {
    let plain = r.storage.is_none()
        && r.continuation.is_none()
        && r.surface.is_none()
        && !r.stream
        && !r.socket
        && r.listen.is_none()
        && !r.is_process()
        && r.long_poll.is_none()
        && !r.upload_progress
        && !r.is_native()
        && !r.is_auth()
        && !r.is_share_ack()
        && r.body_from.is_none()
        && r.body_to.is_none()
        && r.timeout_ms.is_none();
    let scheme = r.url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    let http = matches!(scheme.as_deref(), Some("https" | "http"));
    let body = std::str::from_utf8(&r.body)
        .ok()
        .filter(|b| b.len() <= MAX_CAPABILITY_BODY);
    let (true, true, Some(body)) = (plain, http, body) else {
        return Err(format!(
            "a guest app reaches nothing outside itself but through its page's capabilities, and its \
             fetch capability carries one buffered HTTP(S) exchange, with no deadline and a text body \
             of up to 1 MiB; {} {} is not one",
            r.method, r.url
        ));
    };
    Ok(serde_json::json!({
        "capability": "fetch",
        "request": {
            "method": r.method,
            "url": r.url,
            "headers": r.headers,
            "body": (!body.is_empty()).then_some(body),
            "redirect": r.redirect.name(),
        },
    })
    .to_string())
}

/// The page's answer to a guest's capability call: `{"status", "headers", "body"}`, a status from
/// 200 to 599, headers as `[name, value]` pairs or an object of names and values, each a header the
/// guest's `Headers` takes, and a text body of up to 1 MiB or none; anything else refuses the request
pub(super) fn capability_response(body: &[u8]) -> Outcome {
    let answer = (body.len() <= 2 * MAX_CAPABILITY_BODY)
        .then(|| serde_json::from_slice::<serde_json::Value>(body).ok())
        .flatten()
        .and_then(|v| {
            let status = u16::try_from(v["status"].as_u64()?)
                .ok()
                .filter(|s| (200..=599).contains(s))?;
            let text = |v: &serde_json::Value| v.as_str().map(str::to_owned);
            let headers: Vec<(String, String)> = match &v["headers"] {
                serde_json::Value::Null => Vec::new(),
                serde_json::Value::Object(o) => o
                    .iter()
                    .map(|(k, v)| Some((k.clone(), text(v)?)))
                    .collect::<Option<_>>()?,
                serde_json::Value::Array(pairs) => pairs
                    .iter()
                    .map(|pair| match pair.as_array()?.as_slice() {
                        [name, value] => Some((text(name)?, text(value)?)),
                        _ => None,
                    })
                    .collect::<Option<_>>()?,
                _ => return None,
            };
            // What the guest's `Headers` takes (Fetch): a name is an HTTP token (RFC 9110 §5.6.2), a
            // value a byte string with no line break or NUL
            let token = |k: &String| {
                !k.is_empty()
                    && k.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
            };
            let value = |v: &String| {
                v.chars()
                    .all(|c| c <= '\u{FF}' && !matches!(c, '\r' | '\n' | '\0'))
            };
            if !headers.iter().all(|(k, v)| token(k) && value(v)) {
                return None;
            }
            let body = match &v["body"] {
                serde_json::Value::Null => String::new(),
                b => text(b).filter(|t| t.len() <= MAX_CAPABILITY_BODY)?,
            };
            Some(Response {
                status,
                headers,
                body: body.into_bytes(),
            })
        });
    match answer {
        Some(response) => Outcome::Response(response),
        None => Outcome::Failed {
            kind: FailureKind::Refused,
            message: "its page's fetch capability answered with no response a guest app can take: a status from 200 \
                      to 599, valid headers and a text body of up to 1 MiB"
                .into(),
        },
    }
}

impl crate::batch::Batch {
    /// `{"op":"guestCall","ticket":N,"call":{…}}`: a guest's call of a capability its page passed it,
    /// which the host makes of the page and answers through `fulfill_surface`
    pub fn guest_call(&mut self, ticket: u64, call: &str) {
        self.ops.push(format!(
            "{{\"op\":\"guestCall\",\"ticket\":{ticket},\"call\":{call}}}"
        ));
    }
}
