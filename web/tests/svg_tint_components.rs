//! Web static-build and Node runtime parity check for direct SVG string-prop tint
//! compiled-once component factories (`LLP 1191` S4a, `LLP 1243.002` D3/D4).

use exact_static_web::{build, Build};

fn extract_scripts(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find("<script") {
        let after_open = &rest[open..];
        let Some(gt) = after_open.find('>') else {
            break;
        };
        let body = &after_open[gt + 1..];
        let Some(close) = body.find("</script>") else {
            break;
        };
        out.push_str(&body[..close]);
        out.push('\n');
        rest = &body[close + "</script>".len()..];
    }
    out
}

#[test]
fn svg_tint_compiled_component_matches_web_styles_in_node() {
    let app_json = r#"{"name":"svg-tint-fixture","id":"com.example.svgtint","app":{"id":"com.example.svgtint","name":"svg-tint-fixture"}}"#;
    let forma = "forma svg-tint-fixture\n\ntheme\n  brand = #2563eb\n";
    let contract_src = r##"component App:
  state active = false
  action flip:
    active = !active
  view:
    column:
      button "Flip" press=flip
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="brand")
      ShellIcon(size=16, color="light-dark(#111111, #eeeeee)")
      ShellIcon(size=16, color="currentColor")
      ShellIcon(size=16, color=(active ? "#16a34a" : "#64748b"))

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.json"), app_json).unwrap();
    std::fs::write(dir.path().join("app.forma"), forma).unwrap();
    std::fs::write(dir.path().join("app.contract"), contract_src).unwrap();
    let out = dir.path().join("dist");
    let env = build(&Build {
        app: dir.path().to_path_buf(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "{env:?}");
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let js = extract_scripts(&html);
    assert!(
        js.contains("function _c0("),
        "ShellIcon must emit top-level factory _c0 in web JS"
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(
            r#"
const script = process.argv[1];
class Elem {
  constructor(tag) {
    this.localName = tag;
    this.children = [];
    this.attributes = new Map();
    this.dataset = {};
    this.parentElement = null;
    this._textNode = null;
  }
  get firstElementChild() { return this.children[0] || null; }
  get nextElementSibling() {
    if (!this.parentElement) return null;
    const i = this.parentElement.children.indexOf(this);
    return this.parentElement.children[i + 1] || null;
  }
  get firstChild() { return this._textNode || this.children[0] || null; }
  get textContent() { return this._textNode ? this._textNode.data : ''; }
  set textContent(v) { this._textNode = { data: String(v) }; }
  getAttribute(k) { return this.attributes.has(k) ? this.attributes.get(k) : null; }
  setAttribute(k, v) { this.attributes.set(k, String(v)); }
  removeAttribute(k) { this.attributes.delete(k); }
  appendChild(c) { c.parentElement = this; this.children.push(c); return c; }
  insertBefore(c, ref) {
    if (c.parentElement) c.parentElement.removeChild(c);
    c.parentElement = this;
    const i = ref ? this.children.indexOf(ref) : -1;
    if (i < 0) this.children.push(c); else this.children.splice(i, 0, c);
    return c;
  }
  removeChild(c) {
    const i = this.children.indexOf(c);
    if (i >= 0) this.children.splice(i, 1);
    c.parentElement = null;
    return c;
  }
  remove() { if (this.parentElement) this.parentElement.removeChild(this); }
  contains(n) { return n === this || this.children.some(c => c.contains(n)); }
  closest() { return null; }
  replaceChildren(...nodes) { this.children = []; for (const n of nodes) this.appendChild(n); }
}
const root = new Elem('div');
const cur = new Elem('script');
root.appendChild(cur);
globalThis.document = {
  currentScript: cur,
  createElement: t => new Elem(t),
  createElementNS: (_, t) => new Elem(t),
  querySelectorAll: () => [],
};
globalThis.addEventListener = () => {};
globalThis.window = globalThis;
const parts = script.split('(()=>{');
let main = parts.length > 1 ? '(()=>{' + parts.slice(1).join('(()=>{') : script;
main = main.replace('if(r._log?.length)adopt(r,view());', 'patch(r,view());');
main = main.replace('adopt(r,view());', 'patch(r,view());');
new Function(main)();
function svgs(n, out = []) {
  if (n.localName === 'svg') out.push(n.getAttribute('style') || '');
  for (const c of n.children) svgs(c, out);
  return out;
}
function firstButton(n) {
  if (n.localName === 'button') return n;
  for (const c of n.children) { const f = firstButton(c); if (f) return f; }
  return null;
}
const ev = () => ({ stopPropagation() {}, preventDefault() {} });
const s0 = svgs(root);
if (s0.length !== 5) throw new Error('expected 5 svgs, got ' + s0.length);
if (!s0[0].includes('#ef4444')) throw new Error('hex tint missing: ' + s0[0]);
if (!s0[1].includes('#2563eb')) throw new Error('token tint missing: ' + s0[1]);
if (!s0[2].includes('light-dark(')) throw new Error('light-dark tint missing: ' + s0[2]);
if (!s0[4].includes('#64748b')) throw new Error('initial toggle tint missing: ' + s0[4]);
firstButton(root).onclick(ev());
const s1 = svgs(root);
if (!s1[4].includes('#16a34a')) throw new Error('toggled tint missing: ' + s1[4]);
console.log('NODE_SVG_TINT_OK');
"#,
        )
        .arg(&js)
        .output()
    {
        assert!(
            output.status.success(),
            "SVG tint web runtime failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("NODE_SVG_TINT_OK"),
            "expected NODE_SVG_TINT_OK"
        );
    }
}
