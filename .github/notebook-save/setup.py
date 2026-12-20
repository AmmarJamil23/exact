"""Use the repository's XCTest project and account driver."""
from pathlib import Path
import os, subprocess as sp
HERE = Path(__file__).resolve().parent


def blob(rev, name):
    return sp.check_output(["git", "show", f"{os.environ[rev]}:{name}"])


def create(name, data):
    path = HERE/name
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as f: f.write(data)


def prepare():
    create("cold.py", blob("COLD", ".github/cold-visit/visit.py"))
    create("receipts.py", blob("RECEIPTS", ".github/date-face/capture.py"))
    src = "apple/tool/tests"
    for file in ["project.pbxproj","xcshareddata/xcschemes/Observe.xcscheme"]:
        path = f"Observe.xcodeproj/{file}"
        create(path, blob("DRIVER", f"{src}/dialog_access/{path}"))

    driver = blob("DRIVER", f"{src}/account_simulator/Observe.swift")
    hook = b"default: done = false"
    assert driver.count(hook) == 1
    observe = driver.replace(hook, b"default: done = try savedStep(app, verb, rest)")
    entry = b"  func testScript() throws {"
    assert observe.count(entry) == 1
    observe = observe.replace(entry, entry + b"\n    try recordTestPhone()")
    create("Observe.swift", observe + b"\n" + (HERE/"Saved.swift").read_bytes())


if __name__=="__main__": prepare()
