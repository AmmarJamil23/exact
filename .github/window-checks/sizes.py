"""Measure real Settings windows with the same manifest and resize on each build."""
import json
from pathlib import Path

from appkit import RESULTS, archive, checkout, git, record, run, test

HEAD = "1783047a77e8e0b640e0f83e852521c6c12ef3be"
BASE = "107eda051538dd424cc906cbc20b77a4eeedc042"
FIXTURE = Path("host/macos/tests/menus/links/LinkWindow.swift")
MANIFEST = FIXTURE.with_name("app.json")


def observed(source):
    trace = """
    var rows: [String: [String: [Double]]] = [:]
    func measure(_ key: String, _ win: ExactWindow) {
      let size = win.contentView!.bounds.size
      let minimum = win.contentMinSize
      rows[key] = [
        "content": [Double(size.width), Double(size.height)],
        "minimum": [Double(minimum.width), Double(minimum.height)],
        "frame": [Double(win.frame.width), Double(win.frame.height)],
        "origin": [Double(win.frame.minX), Double(win.frame.minY)],
      ]
    }
    let small = ProcessInfo.processInfo.environment["EXPECT_NAMED"] == "yes"
    measure("main", window)
    let full = window.contentView!.bounds.size"""
    def change(old, new, n=1):
        nonlocal source
        if source.count(old) != n:
            raise ValueError(f"Can't locate {old!r}")
        source = source.replace(old, new)

    mark = "    let settingsMinimum = "
    change(mark, trace + "\n" + mark + "small ? ")
    minimum = "small ? NSSize(width: 540, height: 520)"
    change(minimum, minimum + " : minimum")
    change("width: 600, height: 580", "width: 900, height: 580", 2)
    change("== NSSize(width: 540, height: 560)", "== (small ? NSSize(width: 540, height: 560) : full)")
    change("width: 860, height: 520", "width: 860, height: settingsMinimum.height")
    for line, observation in [
        ("checkMinimum(window, minimum)", 'measure("mainMinimum", window)\n    window.setContentSize(full)'),
        ("let initialPin = dockPin()", 'measure("beforeLink", window)'),
        ("let second = preferences(2)", 'measure("open", second)\n    window.setContentSize(minimum)'),
        ("checkMinimum(second, settingsMinimum)", 'measure("minimum", second)'),
        ("let savedFrame = second.frame", 'measure("save", second)'),
        ("let fromKey = preferences(3)", 'measure("key", fromKey)'),
        ("let fromMenu = preferences(4)", 'measure("menu", fromMenu)'),
        ('checkName(compose, "compose")', 'measure("fallback", compose)'),
        ("choose(beforeClose, pinned: true)", """let file = ProcessInfo.processInfo.environment["WINDOW_REPORT"]!
    let data = try! JSONSerialization.data(withJSONObject: rows, options: [.prettyPrinted, .sortedKeys])
    try! data.write(to: URL(fileURLWithPath: file))"""),
    ]:
        change("    " + line + "\n", "    " + line + "\n    " + observation + "\n")
    return source


def validate(rows, *, small):
    full, minimum = [1140, 720], [820, 540]
    initial, lower = ([540, 560], [540, 520]) if small else (full, minimum)
    expected = {
        "main": (full, minimum), "mainMinimum": (minimum, minimum),
        "beforeLink": (full, minimum), "open": (initial, lower), "minimum": (lower, lower),
        "save": ([900, 580], lower), "key": ([900, 580], lower),
        "menu": ([860, lower[1]], lower), "fallback": (minimum, minimum),
    }
    if rows.keys() != expected.keys():
        raise ValueError(f"Wrong set of windows: {rows.keys()}")
    for key, wanted in expected.items():
        actual = rows[key]["content"], rows[key]["minimum"]
        if actual != wanted:
            raise ValueError(f"{key}: expected {wanted}, saw {actual}")
    if rows["key"] != rows["save"]:
        raise ValueError("Settings lost its saved frame")


def main():
    checkout(HEAD)
    fixture, manifest = observed(FIXTURE.read_text()), MANIFEST.read_text()
    original = json.loads(manifest)
    del original["host"]["macos"]["window"]["named"]
    for revision, config, small, label in [
        (HEAD, manifest, True, "fix"), (HEAD, json.dumps(original), False, "no-override"),
        (BASE, manifest, False, "base"),
    ]:
        if revision != git("rev-parse", "HEAD"):
            checkout(revision)
        folder = RESULTS / label
        try:
            FIXTURE.write_text(fixture)
            MANIFEST.write_text(config)
            record(folder)
            report = folder / "windows.json"
            test("menus::settings_link_opens_and_reuses_its_own_window",
                 WINDOW_REPORT=str(report), EXPECT_NAMED="yes" if small else "no")
            if (set(git("diff", "--name-only", "HEAD").splitlines()) - {str(FIXTURE), str(MANIFEST)}
                    or FIXTURE.read_text() != fixture or MANIFEST.read_text() != config
                    or git("rev-parse", "HEAD") != revision):
                raise RuntimeError("The app inputs changed")
            rows = json.loads(report.read_bytes())
            print(label, rows, flush=True)
            validate(rows, small=small)
            archive(Path("target/macos-link-window/Links.app"), folder)
        finally:
            run("git", "restore", "--", FIXTURE, MANIFEST)


if __name__ == "__main__":
    main()
