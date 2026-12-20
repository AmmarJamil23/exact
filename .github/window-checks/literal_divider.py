"""Which text did selecting the rule leave in the editor and the scene?"""
import json
from pathlib import Path
import re
import traceback

from appkit import RESULTS, archive, checkout, git, record, run, test
from divider_fixture import once, section
from fieldbook import DIRECT, FIXTURE, WORKER, check, check_inputs, observed

LITERAL = "17b24e4db55fa7ce5edd4d0c67c90dae550fa015"
SMART = "d1152d2468fa50dede817b01e44a9e2666fbed93"


def exercise(fixture, fix, variant):
    if not fix:
        setting = "editor.isAutomaticDashSubstitutionEnabled,"
        fixture = once(fixture, "!" + setting, setting)
    if variant != "type-crlf":
        fixture = once(
            fixture,
            section(fixture, "    editor.insertText(intro,", "    let marked = saved + sample"),
            "    editor.insertText(sample, replacementRange: editor.selectedRange())\n",
        )
    if variant == "insert-lf":
        fixture = once(fixture, r'list = "\r\n', r'list = "\n')
        fixture = once(fixture, r'---\r\n', r'---\n')
        fixture = once(fixture, section(fixture, "    // Moving left", "    editor.setSelectedRange(across)"), "")
    return observed("\n".join(
        re.sub(r"\bprecondition\((?!condition\(\),)", f"verifyFieldbookLine({i}, ", line)
        for i, line in enumerate(fixture.split("\n"), 1)
    )) + r"""
private func verifyFieldbookLine(
  _ line: Int, _ condition: @autoclosure () -> Bool, _ message: @autoclosure () -> String = ""
) {
  if !condition() { fatalError("Fieldbook test failed at \(line) \(message())") }
}
"""


def selection(folder, worker, fix):
    before, after = [json.loads((folder / f"{s}.json").read_bytes()) for s in ["drawn", "selected"]]
    for row in [before, after]:
        if (row["worker"] is not worker or row["smartDashes"] is not (not fix)
                or row["editor"] != row["scene"] or row["expected"] != before["expected"]):
            raise ValueError(row)
    src = before["expected"]
    if (before["editor"] != src or src.count("---") != 1 or not before["ink"]
            or after["ink"] or after["editor"] != (src if fix else src.replace("---", "—"))):
        raise ValueError(f"Before selection {before}\nAfter selection {after}")
    if fix:
        check(folder, worker=worker, fixed=True)
    else:
        end = len(src.split("---")[0].encode("utf-16-le")) // 2 + 1
        if after["selection"] != [end, 0] or (folder / "deleted.json").exists():
            raise ValueError(after)
        print("Selecting the divider saved an em dash and moved the caret to", end, flush=True)


def main():
    errors = []
    for fix, revision in [(True, LITERAL), (False, SMART)]:
        checkout(revision)
        reference = git("show", f"{LITERAL}:{FIXTURE}") + "\n"
        for name in [WORKER, DIRECT]:
            worker = name == WORKER
            root = RESULTS / ("literal" if fix else "smart") / ("worker" if worker else "main")
            for variant in (["original", "type-crlf", "insert-crlf", "insert-lf"] if fix else ["insert-lf"]):
                folder = root / variant
                try:
                    fixture = None if variant == "original" else exercise(reference, fix, variant)
                    if fixture:
                        FIXTURE.write_text(fixture)
                    check_inputs(revision, fixture)
                    record(folder)
                    test(name, expect_failure=not fix, CAPTURES=str(folder))
                    check_inputs(revision, fixture)
                    if worker and variant == ("original" if fix else "insert-lf"):
                        archive(Path("target/macos-fieldbook-window/Fieldbook.app"), folder)
                    if fixture:
                        selection(folder, worker, fix)
                except (ValueError, RuntimeError, FileNotFoundError) as failure:
                    traceback.print_exc()
                    errors.append(f"{folder.relative_to(RESULTS)}: {failure}")
                finally:
                    run("git", "restore", "--", FIXTURE)
    if errors:
        raise RuntimeError("\n".join(errors))


if __name__ == "__main__":
    main()
