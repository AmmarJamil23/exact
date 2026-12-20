//! End-to-end headless `vt100` tests for `exact-tui-stub` (`ibex3` LLP 0016.001):
//! 1. Fullscreen Contract + TS async worker roundtrip (`Key` -> `mutation` -> `resource` -> `vt100`).
//! 2. Granular source invalidation (`tui.invalidate("getFeed")`) + single-flight coalescing:
//!    - 50 rapid updates coalesce with zero dropped final tokens
//!    - Unrelated `getMeta()` resource is asked ONCE and NEVER re-run (`metaCalls === 1`)
//!    - `contract::typescript(&plan)` emits `export type ResourceSource = ...`

use exact_terminal::{After, CallHandler, Host, Key, Mode, Vt};
use exact_tui_stub::{TsWorkerBridge, WorkerConfig, wait_for_async_settle};
use ibex_compile::{CompileOptions, compile_source};
use ibex_standalone::vfs::EmbeddedVfs;
use std::time::Duration;

fn compile_js(source: &str, filename: &str) -> Vec<u8> {
    compile_source(
        source,
        &CompileOptions {
            filename: filename.into(),
            return_module_namespace: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile_source")
}

#[test]
fn granular_invalidation_coalescing_async_mutation_and_vt100() {
    let contract_src = r#"
type StaticMeta = {
  title: string = "ExactTui",
  calls: number = -1,
}

type Feed = {
  count: number,
  last: string,
}

type Ack = {
  ok: bool,
}

component App:
  state filter = "all"
  resource meta = getMeta() as shape StaticMeta
  resource rows = getRows() as shape StaticMeta[]
  resource badList = wrongList() as shape StaticMeta[]
  resource badRow = wrongRow() as shape StaticMeta[]
  resource typed = typedRow() as shape StaticMeta
  resource feed = getFeed(filter) as shape Feed
  mutation burstRes as shape Ack
  mutation quitRes as shape Ack

  action onKey(k: string):
    if k == "b":
      send burstRes = runBurst()
    if k == "f":
      filter = "hot"
    if k == "q":
      send quitRes = requestQuit()

  view:
    column width="100%" height="100%" keydown=onKey:
      text `${meta.title} metaCalls=${meta.calls}`
      text `rows=${rows.length} errors=${failed(badList)}/${failed(badRow)}/${failed(typed)}`
      text `filter=${filter} count=${feed.count} last=${feed.last}`
"#;

    let plan = contract::compile_terminal(contract_src).expect("compile terminal view");

    let dts = contract::typescript(&plan).expect("contract::typescript");
    assert!(
        dts.contains("export type ResourceSource = \"getFeed\" | \"getMeta\" | \"getRows\" | \"typedRow\" | \"wrongList\" | \"wrongRow\";"),
        "expected ResourceSource union in generated d.ts, got:\n{dts}"
    );

    let js_src = r#"
let metaCalls = 0;
let count = 0;
let last = "init";

export function getMeta() {
  return { calls: ++metaCalls };
}

export function getRows() {
  return Object.defineProperty([null], "0", { get() { return {}; } });
}
export function typedRow() { return new Uint8Array([1]); }
export function wrongList() { return {}; }
export function wrongRow() { return [{}, []]; }

export function getFeed(filter) {
  return { count, last: `${filter}:${last}` };
}

export async function runBurst() {
  for (let i = 1; i <= 50; i++) {
    count = i;
    last = `tok-${i}`;
    tui.invalidate("getFeed");
  }
  await new Promise((r) => setTimeout(r, 15));
  count = 51;
  last = "tok-final";
  tui.invalidate("getFeed");
  return { ok: true };
}

export function requestQuit() {
  process.exit(0);
  return { ok: true };
}
"#;

    let ibc_bytes = compile_js(js_src, "app.js");

    let dir = std::env::temp_dir().join(format!("exact-tui-print-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("terminal.plan"), plan.encode()).unwrap();
    std::fs::write(dir.join("app.ibc"), &ibc_bytes).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact-tui-stub"))
        .current_dir(&dir)
        .args(["--headless-print", "80x12", "terminal.plan", "app.ibc"])
        .output();
    std::fs::remove_dir_all(dir).unwrap();
    let output = output.unwrap();
    assert!(output.status.success(), "{output:?}");
    let printed = String::from_utf8(output.stdout).unwrap();

    let bridge = TsWorkerBridge::spawn(WorkerConfig {
        plan: plan.clone(),
        ibc_bytes,
        is_snapshot: false,
        vfs: EmbeddedVfs::new(),
        argv: vec!["test-tui".into()],
        web_fetch: true,
        lockdown: true,
        allow_piped_stdin: false,
        hot_reload_enabled: false,
        aot: None,
    })
    .expect("spawn TsWorkerBridge");

    let mut host = Host::boot(plan, "/", bridge, (), Mode::Fullscreen, 80, 12).expect("Host::boot");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("initial settle");

    let mut vt = Vt::new(&host);
    vt.render(&mut host);
    let check = |screen: String, feed: &str| {
        for expected in ["ExactTui metaCalls=1", "rows=1 errors=true/true/true", feed] {
            assert!(screen.contains(expected), "missing {expected} in {screen}");
        }
    };
    let initial = "filter=all count=0 last=all:init";
    check(printed, initial);
    check(vt.text_since(0), initial);

    // Trigger async 50-token burst + trailing final token via keypress 'b'
    let after = host.handle_key(Key::Char('b')).expect("key b");
    assert_eq!(after, After::Continue);
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("post-burst settle");

    vt.render(&mut host);
    check(vt.text_since(0), "filter=all count=51 last=all:tok-final");

    // Change Contract-owned filter state via keypress 'f'
    let _ = host.handle_key(Key::Char('f')).expect("key f");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("post-filter settle");
    vt.render(&mut host);
    check(vt.text_since(0), "filter=hot count=51 last=hot:tok-final");

    // Trigger soft process.exit(0) via keypress 'q' — must NOT kill the test process!
    let _ = host.handle_key(Key::Char('q')).expect("key q");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("post-quit settle");
    assert!(host.calls().should_quit(), "expected should_quit() == true");
    assert_eq!(host.calls().exit_code(), 0);
}

#[test]
fn retained_surfaces_pixels_cells_zero_engine_turn_and_modal_composition() {
    let contract_src = r#"
type Status = {
  resizes: number,
  presented: number,
  caps: string,
}

type Ack = {
  ok: bool,
}

component App:
  resource status = getStatus() as shape Status
  mutation drawCmd as shape Ack
  mutation quitCmd as shape Ack

  action onKey(k: string):
    if k == "d":
      send drawCmd = drawNextFrame()
    if k == "m":
      showModal("picker")
    if k == "q":
      send quitCmd = quitApp()

  view:
    column width="100%" height="100%" keydown=onKey:
      text `status resizes=${status.resizes} presented=${status.presented} caps=${status.caps}`
      row flex=1 min-height=0:
        column id="video" flex=1 border="1px solid #666":
          text "HUD"
        column id="qr" width="12ch" border="1px solid #666"
      dialog id="picker":
        column padding="1lh 2ch" border="1px solid #fff":
          text "MODAL OVER VIDEO"
"#;

    let plan = contract::compile_terminal(contract_src).expect("compile terminal view");

    let js_src = r#"
let resizes = 0;
let presented = 0;
let capsDesc = "init";
let frameIdx = 0;

const video = tui.surface("video");
const qr = tui.surface("qr");

tui.onCapabilitiesChange((c) => {
  capsDesc = `${c.colors}:${c.cellPxW}x${c.cellPxH}`;
});

video.onResize((g) => {
  if (g.visible) {
    resizes++;
    paintVideo("sextant");
  }
});

video.onFramePresented((_ack) => {
  presented++;
  tui.invalidate("getStatus");
});

function paintVideo(mode) {
  const w = 16;
  const h = 12;
  const rgb = new Uint8Array(w * h * 3);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 3;
      const hi = ((x + frameIdx) % w) < (w / 2);
      rgb[i] = hi ? 240 : 15;
      rgb[i + 1] = hi ? 40 : 80;
      rgb[i + 2] = hi ? 30 : 230;
    }
  }
  video.presentPixels(w, h, rgb, { format: "rgb24", mode, fit: "stretch" });
}

function paintQr() {
  const cols = 4;
  const rows = 2;
  const buf = new Uint8Array(cols * rows * 12);
  const dv = new DataView(buf.buffer);
  const glyphs = [0x1b, 0x2588, 0x2580, 0x51, 0x52, 0x2584, 0x2588, 0x21];
  for (let i = 0; i < cols * rows; i++) {
    const off = i * 12;
    dv.setUint32(off, glyphs[i], true);
    buf[off + 4] = 250;
    buf[off + 5] = 250;
    buf[off + 6] = 250;
    buf[off + 7] = 0x03; // HAS_FG | HAS_BG
    buf[off + 8] = 10;
    buf[off + 9] = 10;
    buf[off + 10] = 10;
  }
  qr.presentCells(cols, rows, buf);
}

paintQr();

export function getStatus() {
  return { resizes, presented, caps: capsDesc };
}

export function drawNextFrame() {
  frameIdx += 3;
  paintVideo("halfblock");
  return { ok: true };
}

export function quitApp() {
  process.exit(0);
  return { ok: true };
}
"#;

    let ibc_bytes = compile_js(js_src, "surface_app.js");

    let bridge = TsWorkerBridge::spawn(WorkerConfig {
        plan: plan.clone(),
        ibc_bytes,
        is_snapshot: false,
        vfs: EmbeddedVfs::new(),
        argv: vec!["surface-tui".into()],
        web_fetch: false,
        lockdown: true,
        allow_piped_stdin: false,
        hot_reload_enabled: false,
        aot: None,
    })
    .expect("spawn TsWorkerBridge");

    let mut host = Host::boot(plan, "/", bridge, (), Mode::Fullscreen, 60, 14).expect("Host::boot");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("initial settle");
    host.set_capabilities(
        exact_terminal::ColorDepth::TrueColor,
        exact_terminal::image::Protocol::Kitty,
        (10, 20),
        true,
    );
    host.sync_surface_layout();

    // Give TS worker a moment to process initial onResize + onCapabilitiesChange and present.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while host.surface_generation() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        host.surface_generation() >= 2,
        "expected both qr and video surfaces to present frames"
    );
    // Surface-only wakes MUST NOT claim engine work!
    assert!(
        !host.calls().has_engine_work(),
        "surface presentation must not mark CoreEngine work dirty"
    );

    let mut vt = Vt::new(&host);
    let ansi0 = vt.render(&mut host);
    let screen0 = vt.text_since(0);
    // Child HUD overlay renders on top of the video surface; QR cells render with ESC stripped.
    assert!(
        screen0.contains("HUD"),
        "expected child HUD over surface:\n{screen0}"
    );
    assert!(
        screen0.contains("█▀Q"),
        "expected QR cell glyphs in screen:\n{screen0}"
    );
    assert!(
        ansi0.contains("\x1b[38;2;"),
        "expected truecolor SGR escapes from surface rasterizer"
    );

    // Trigger a new halfblock video frame via 'd' and verify surface_generation advances.
    let sgen_before = host.surface_generation();
    let _ = host.handle_key(Key::Char('d')).expect("key d");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("draw settle");
    assert!(host.surface_generation() > sgen_before);
    vt.render(&mut host);
    let screen1 = vt.text_since(0);
    assert!(
        screen1.contains('▀'),
        "expected half-block glyph in screen:\n{screen1}"
    );

    // Open modal dialog over live video: modal text must appear cleanly above the surface.
    let _ = host.handle_key(Key::Char('m')).expect("key m");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("modal settle");
    vt.render(&mut host);
    let screen2 = vt.text_since(0);
    assert!(
        screen2.contains("MODAL OVER VIDEO"),
        "expected modal dialog above live surface:\n{screen2}"
    );
    assert!(
        screen2.contains("presented=") && !screen2.contains("presented=0"),
        "expected onFramePresented callback to fire post-flush:\n{screen2}"
    );
    assert!(
        screen2.contains("caps=truecolor:10x20"),
        "expected onCapabilitiesChange callback to report probed capabilities:\n{screen2}"
    );

    // Dismiss modal first (modal scopes keys per LLP 1211 D5), then quit cleanly.
    let _ = host.handle_key(Key::Named("Escape")).expect("key esc");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("esc settle");
    let _ = host.handle_key(Key::Char('q')).expect("key q");
    wait_for_async_settle(&mut host, Duration::from_secs(3)).expect("quit settle");
    assert!(host.calls().should_quit());
    assert_eq!(host.calls().exit_code(), 0);
}
