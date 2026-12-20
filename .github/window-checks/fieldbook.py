"""Check the same TextKit row in both Fieldbook builds."""
import json
import shutil
from pathlib import Path

from appkit import RESULTS, archive, checkout, git, record, run, test

HEAD = "a91edbd4b4140e3b75a74bff6544ac9a29b56cf9"
BASE = "6a1bdc6ac4c6597f1c056ad1f1d6772ce505ae06"
FIXTURE = Path("host/macos/tests/FieldbookWindow.swift")
WORKER = "fieldbook_uses_real_appkit_editing_and_restores_the_workspace"
DIRECT = "fieldbook_workspace_on_main"
PRODUCT = Path("target/macos-fieldbook-window/Fieldbook.app")


def observed(source):
    capture = Path(__file__).with_name("RecordDivider.swift").read_text()
    changes = [
        ("func until(_ line: UInt = #line,", "func until(_ line: UInt = #line, onTimeout: (() -> Void)? = nil,"),
        (r'precondition(condition(), "worker never settled at \(line)")',
         r'if !condition() { onTimeout?(); fatalError("Fieldbook did not settle at \(line)") }'),
        ("    until { dividerVisible() }", capture + """
    until(onTimeout: { recordDivider("missing") }) { dividerVisible() }
    recordDivider("drawn")"""),
    ]
    for stage, condition in [
        ("selected", "!dividerVisible()"),
        ("deleted", "host.snapshot?.text(id) == deleted"),
        ("undo", "host.snapshot?.text(id) == marked && dividerVisible()"),
    ]:
        line = "    until { " + condition + " }"
        if stage == "selected":
            line = "    editor.setSelectedRange(across)\n" + line
        changes.append((line, line + f'\n    recordDivider("{stage}")'))
    last = r'    print("Checked workspace edits and draft discard, worker=\(macCoreOffMain)")'
    changes.append((last, last + """
    let result = ProcessInfo.processInfo.environment["CAPTURES"]! + "/finished"
    try! "done".write(toFile: result, atomically: false, encoding: .utf8)"""))
    for old, new in changes:
        if source.count(old) != 1:
            raise ValueError(f"Can't locate {old!r}")
        source = source.replace(old, new)
    return source


def check(folder, *, worker, fixed):
    expected = {"drawn", "selected", "deleted", "undo"} if fixed else {"missing"}
    if {p.stem for p in folder.glob("*.json")} != expected:
        raise ValueError(f"Wrong divider checkpoints in {folder}")
    rows = {}
    for stage in sorted(expected):
        data = json.loads((folder / f"{stage}.json").read_bytes())
        print(folder.name, stage, data, flush=True)
        rows[stage] = data
        with (folder / f"{stage}.png").open("rb") as png:
            if png.read(8) != b"\x89PNG\r\n\x1a\n":
                raise ValueError(f"{stage} is missing its editor image")
        ink = stage in ("drawn", "undo")
        if (data["worker"] is not worker or data["committed"] is not True
                or data["intact"] is not (stage != "deleted") or (ink and data["surface"] <= data["column"] / 2)
                or (stage != "deleted" and data["ink"] is not ink)):
            raise ValueError(f"{stage} in {folder.name}: {data}")
    if fixed:
        drawn, selected, deleted, undo = (rows[k] for k in ("drawn", "selected", "deleted", "undo"))
        span = selected["selection"]
        if (any(row["across"] != span for row in rows.values()) or span[1] <= 3
                or drawn["utf16"] - deleted["utf16"] != span[1] or drawn["utf16"] != undo["utf16"]):
            raise ValueError(f"Wrong delete or undo range in {folder}")
        if (folder / "finished").read_text() != "done":
            raise ValueError("The app quit before the test finished")


def check_inputs(revision, fixture=None):
    changed = git("diff", "--name-only", "HEAD")
    allowed = changed == str(FIXTURE) and FIXTURE.read_text() == fixture if fixture else not changed
    if not allowed or git("rev-parse", "HEAD") != revision:
        raise RuntimeError("Unexpected checkout or test input")


def main():
    checkout(HEAD)
    original = RESULTS / "published"
    record(original)
    test(WORKER)
    check_inputs(HEAD)
    archive(PRODUCT, original)
    shutil.copy(PRODUCT.parent / "markdown.png", original)
    instrumented = observed(FIXTURE.read_text())
    for revision in [HEAD, BASE]:
        if revision == BASE:
            checkout(BASE)
        fixed = revision == HEAD
        try:
            FIXTURE.write_text(instrumented)
            for name in [WORKER, DIRECT]:
                worker = name == WORKER
                folder = RESULTS / ("fix" if fixed else "base") / ("worker" if worker else "main")
                check_inputs(revision, instrumented)
                record(folder)
                test(name, expect_failure=not fixed, CAPTURES=str(folder))
                check_inputs(revision, instrumented)
                check(folder, worker=worker, fixed=fixed)
                if not fixed and worker:
                    archive(PRODUCT, folder)
        finally:
            run("git", "restore", "--", FIXTURE)


if __name__ == "__main__":
    main()
