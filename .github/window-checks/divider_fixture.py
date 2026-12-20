"""Keep the full Fieldbook exercise and make a short path to the same editor."""
import re
from pathlib import Path

from fieldbook import HEAD, FIXTURE, observed
from appkit import git

TESTS = Path("host/macos/tests/appkit_hardware.rs")


def once(source, old, new):
    if source.count(old) != 1:
        raise ValueError(f"Expected one {old!r}")
    return source.replace(old, new)


def section(source, start, end):
    if source.count(start) != 1 or source.count(end) != 1:
        raise ValueError(f"Can't isolate {start!r} through {end!r}")
    i, j = source.index(start), source.index(end)
    if i >= j:
        raise ValueError("Reversed source range")
    return source[i:j]


def builder(tests):
    setup = section(tests, "fn fieldbook_workspace_on_main() {\n", "\nfn exercise_window(")
    setup = setup[setup.index("    let ws"):setup.index("    exercise_window(")]
    # Line numbers for the test executable. Keep the release build untouched.
    start = tests.index("\nfn build_window_fixture(")
    tests = tests[:start] + once(
        tests[start:], '"-Osize",', '"-Osize",\n            "-gline-tables-only",'
    )
    return tests + """
#[test]
#[ignore = "builds the fixture for the Fieldbook replay"]
fn build_fieldbook_replay() {
""" + setup + """    let (source, out) = match std::env::var("ENGINE").unwrap().as_str() {
        "worker" => (app.as_path(), "target/macos-fieldbook-window"),
        "main" => (direct.path(), "target/macos-fieldbook-direct"),
        name => panic!("unknown engine {name}"),
    };
    let home = build_window_fixture(
        source,
        &ws.join(out),
        "Fieldbook",
        include_str!("FieldbookWindow.swift"),
        WindowMode::Offscreen,
    )
    .keep();
    fs::write(
        std::env::var_os("FIXTURE_PATH").unwrap(),
        home.to_str().unwrap(),
    )
    .unwrap();
}
"""


TRACE = r"""
private func verifyFieldbookLine(
  _ line: Int, _ condition: @autoclosure () -> Bool, _ message: @autoclosure () -> String = ""
) {
  if !condition() {
    let error = "FieldbookWindow.swift:\(line) failed \(message())"
    FileHandle.standardError.write(Data((error + "\n").utf8))
    fatalError(error)
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    switch ProcessInfo.processInfo.environment["EXERCISE"] {
    case "focused": exerciseDivider()
    case "full": exerciseWorkspace()
    default: fatalError("Choose a Fieldbook exercise")
    }
  }
}
"""


def exercises(original):
    full = observed("\n".join(
        re.sub(r"\bprecondition\((?!condition\(\),)", f"verifyFieldbookLine({i}, ", line)
        for i, line in enumerate(original.split("\n"), 1)
    ))
    full = once(full, "func exerciseWindow()", "func exerciseWorkspace()")

    def take(start, end):
        return section(full, "    " + start, "    " + end)

    focused = "extension ExactMacAppDelegate {\n  @MainActor func exerciseDivider() {\n"
    focused += take("// Rust canonicalizes", "func descendant")
    focused += take("func capture(_ name: String, from", "func focusField")
    focused += take("func key(_", "func saveCommands")
    i = full.index("    func until(")
    focused += full[i:full.index("\n    }\n", i)] + "\n    }\n"
    focused += """
    until { find("new-note-btn") != nil }
    press("new-note-btn")
    until { appOpenDialogsCount(host) == 1 && find("sheet-create") != nil }
    let create = host.views[find("sheet-create")!] as! SceneControlView
    precondition(create.accessibilityPerformPress())
    until { appOpenDialogsCount(host) == 0 && find("editor-body") != nil && macDraftReady(host) }
    cancelAppClock(host)
    if macCoreOffMain { _ = exact_session_live_clock(host.session!, { 0 }) }
    let id = find("editor-body")!
    let editor = (host.views[id] as! SceneTextAreaScroll).textArea
    window.becomeKey()
    precondition(window.makeFirstResponder(editor) && editor.string.isEmpty)
    let saved = "Bring a pencil and the students' guide."
    editor.insertText(saved, replacementRange: editor.selectedRange())
    until { host.snapshot?.text(id) == saved }
    editor.breakUndoCoalescing()
"""
    focused += take("func font(at", "until {\n      host.snapshot?.text(id) == bold")
    focused += take("let sample =", "let enter =")
    focused += full[full.index("    let result = ProcessInfo"):]
    return full + "\n" + focused + TRACE


def inputs():
    original = git("show", f"{HEAD}:{FIXTURE}") + "\n"
    return {TESTS: builder(TESTS.read_text()), FIXTURE: exercises(original)}
