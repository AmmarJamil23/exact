"""Watch AppKit's policy as the status item shows, minimizes and closes its window."""
import json
import plistlib
from pathlib import Path
from tempfile import TemporaryDirectory

from appkit import RESULTS, archive, checkout, git, record, run, test
from divider_fixture import once
from status_launch import launch_test

BASE = "1783047a77e8e0b640e0f83e852521c6c12ef3be"
HEAD = "1e482d449abc68bf6cd00cbb9f7154c1d9316581"
MENU = Path("host/macos/tests/menus")
RUST, SWIFT = MENU / "mod.rs", MENU / "AccessoryWindow.swift"
PATCH = Path(__file__).resolve().with_name("dock-tests.patch")

SAMPLE = """
    var rows = [[String: Any]]()
    func sample(_ step: String) {
      let policy = NSApp.activationPolicy()
      rows.append([
        "step": step, "worker": macCoreOffMain, "headless": ExactWindow.headless,
        "policy": policy == .regular ? "regular" : policy == .accessory ? "accessory" : "other",
        "visible": window.isVisible, "minimized": window.isMiniaturized, "active": NSApp.isActive,
        "kept": keptWindow.active, "retired": host.retired,
      ])
      let file = URL(fileURLWithPath: ProcessInfo.processInfo.environment["OBSERVATIONS"]!)
      try! JSONSerialization.data(withJSONObject: rows, options: [.prettyPrinted, .sortedKeys])
        .write(to: file)
    }
"""


def fixtures():
    # Apply the test change to its exact parent once. Use it on both products.
    with TemporaryDirectory(dir=RESULTS.parent) as tmp:
        root = Path(tmp)
        for path in [RUST, SWIFT]:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(git("show", f"{HEAD}:{path}") + "\n")
        run("git", "apply", PATCH, cwd=root)
        if {p.relative_to(root) for p in root.rglob("*") if p.is_file()} != {RUST, SWIFT}:
            raise ValueError("Unexpected patch")
        swift, rust = (root / SWIFT).read_text(), (root / RUST).read_text()
    for anchor, before in [
        ("    func find(", SAMPLE),
        ('          fatalError("waiting', '          sample("timeout: " + label)\n'),
        ("    }\n    func press(", "      sample(state)\n"),
        ("    if expectsWorker {", '    sample("frame")\n'),
        ("      window.deminiaturize(nil)", '      sample("minimized")\n'),
        ("    }\n    window.performClose(nil)\n    page(\"hidden kept 1\")", '      sample("restored")\n'),
        ("    precondition(FileManager", '    sample("retired")\n'),
    ]:
        swift = once(swift, anchor, before + anchor)
    rust = once(rust, "target/macos-{policy}-{worker}-{visible}", "target/replay-status-{worker}")
    rust += """
#[test]
#[ignore = "test one entry in the policy matrix"]
fn replay_one_dock_policy() {
    let var = |key| std::env::var(key).unwrap();
    accessory_window(
        var("WORKER").parse().unwrap(),
        &var("POLICY"),
        var("VISIBLE").parse().unwrap(),
    );
}
"""
    runner = MENU.parent / "appkit_hardware.rs"
    swift, harness = launch_test(swift, runner.read_text())
    return {RUST: rust, SWIFT: swift, runner: harness}


def verify_rows(rows, *, worker, visible, dynamic):
    minimize = dynamic and visible
    opening = [] if worker else ["visible live 0"]
    mini = ["minimized", "restored"] if minimize else []
    steps = ["frame", *opening, "hidden kept 0", "visible live 1", *mini, "hidden kept 1",
             "visible live 2", "hidden kept 2", "visible live 3", "retired"]
    if [row["step"] for row in rows] != steps:
        raise ValueError("Incomplete lifecycle")
    for row in rows:
        step = row["step"]
        if row["worker"] is not worker or row["headless"] is not (not visible):
            raise ValueError(f"Wrong host at {step}")
        if row["retired"] != (step == "retired") or row["minimized"] != (step == "minimized"):
            raise ValueError(f"Wrong window state at {step}")
        if step in ("frame", "retired"):
            continue
        kept = step.startswith("hidden")
        expected = "regular" if dynamic and visible and not kept else "accessory"
        if row["kept"] is not kept or row["policy"] != expected:
            raise ValueError(f"{step} should use {expected} activation")


def main():
    errors = []
    for pin, label, pairs in [
        (HEAD, "fix", [(True, True), (False, True), (True, False)]),
        (BASE, "base", [(False, True)]),
    ]:
        checkout(pin)
        sources = fixtures()

        def verify():
            changed = set(git("diff", "--name-only", "HEAD").splitlines())
            if (git("rev-parse", "HEAD") != pin or changed != {str(p) for p in sources}
                    or any(p.read_text() != s for p, s in sources.items())):
                raise ValueError("Product or test inputs changed")

        try:
            for path, source in sources.items():
                path.write_text(source)
            for worker in [True, False]:
                for dynamic, visible in pairs:
                    policy = "regularWhenOpen" if dynamic else "accessory"
                    case = Path(label, "worker" if worker else "main", policy, "visible" if visible else "offscreen")
                    folder = RESULTS / case
                    trace = folder / "dock.json"
                    record(folder)
                    flag = str(worker).lower()
                    product = Path(f"target/replay-status-{flag}") / ("Agenda.app" if worker else "Notes.app")
                    verify()
                    try:
                        test("menus::replay_one_dock_policy", POLICY=policy, VISIBLE=str(visible).lower(),
                             WORKER=flag, OBSERVATIONS=str(trace))
                        rows = json.loads(trace.read_bytes())
                        verify_rows(rows, worker=worker, visible=visible, dynamic=dynamic)
                        config = plistlib.loads((product / "Contents/Info.plist").read_bytes())
                        if (config.get("LSUIElement") is not True
                                or config.get("ExactDockWhenOpen", False) is not dynamic):
                            raise ValueError("Wrong release manifest")
                        if visible:
                            archive(product, folder)
                    except (ValueError, RuntimeError, FileNotFoundError) as e:
                        errors.append(f"{case} {e}")
                    if trace.exists():
                        print(case, [(r["step"], r["policy"]) for r in json.loads(trace.read_bytes())], flush=True)
                    verify()
        finally:
            run("git", "restore", "--", *sources)
    if errors:
        raise RuntimeError("\n".join(errors))


if __name__ == "__main__":
    main()
