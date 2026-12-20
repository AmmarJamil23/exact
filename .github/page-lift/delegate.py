"""Try the same new row test with both menu delegates before building apps."""
import hashlib
import subprocess as sp
from pathlib import Path

from build import PINS, TEMP
from check import CTL, RESULTS, git, iphone, run, write

MAIN = ["5e712c4fd6ce2c32e5fa7b9981c59532a8ac39fb","d68ede2d5a58e80c1618d5d3e74d5eb4932d1b5a"]
OUT = RESULTS / "delegate"
SUBJECTS = {"ready": PINS["base"], "main": MAIN, **PINS}
BAD = {"main": "FAIL: the link lifted without its neighbouring button",
       "base": "FAIL: the page covered the lifting row"}


def source(rev, path):
    return sp.check_output(["git", "show", f"{rev}:{path}"])


def extract(test):
    _, program = test.split(b"\nfn link_menu() -> Probe {")
    before, after = program.split(b'r#"')
    assert b'LinkFixture.swift' in before
    body, _ = after.split(b'"#,')
    return body


def program(arm, sdk):
    rev, tree = SUBJECTS[arm]
    if git("rev-parse", rev + "^{tree}") != tree:
        raise ValueError("Wrong source tree")
    folder = TEMP / (arm + "-delegate")
    folder.mkdir()
    files = [folder / (name + ".swift") for name in ("BarMenu", "LinkPreview", "Control", "LinkMenu")]
    for file in files:
        file.write_bytes(source(rev, "apple/swift/" + file.name))
    files.append(folder / "LinkFixture.swift")
    fixture_pin = rev if arm == "ready" else PINS["owned"][0]
    test = source(fixture_pin, "apple/tool/tests/native_bar_identifiers.rs")
    fixture = extract(test)
    if arm not in ("ready", "owned"):
        fixture += b"\ntypealias SceneMenus = Void\n"
        fixture = fixture.replace(b"var menus = SceneMenus()", b"var menus: SceneMenus = SceneMenus()")
    files[-1].write_bytes(fixture)
    binary = OUT / arm
    args = ["xcrun", "--sdk", "iphonesimulator", "swiftc", "-parse-as-library", "-whole-module-optimization", "-swift-version", "5",
            "-D", "FIELD", "-sdk", sdk, "-target", "arm64-apple-ios17.0-simulator",
            "-framework", "UIKit", "-framework", "Foundation", *map(str, files), "-o", str(binary)]
    write(OUT / (arm + ".json"), dict(pin=SUBJECTS[arm], fixture=fixture_pin, argv=args, inputs={
        file.name: hashlib.sha256(file.read_bytes()).hexdigest() for file in files
    }))
    run(*args)
    return binary


def main():
    OUT.mkdir(parents=True)
    sdk = sp.check_output(["xcrun", "--sdk", "iphonesimulator", "--show-sdk-path"], text=True).strip()
    probes = {arm: program(arm, sdk) for arm in SUBJECTS}
    failed = []
    with iphone("delegate", "27.2", "iPhone-17-Pro") as device:
        for arm, binary in probes.items():
            argv = [*CTL, "spawn", device, str(binary), "clean"]
            try:
                p = sp.run(argv, capture_output=True, text=True, timeout=480 if arm == "ready" else 180)
            except sp.TimeoutExpired as error:
                write(OUT / (arm + "-run.json"), dict(
                    argv=argv, timeout=error.timeout,
                    stdout=(error.stdout or b"").decode(errors="replace"),
                    stderr=(error.stderr or b"").decode(errors="replace")))
                failed.append(arm)
                continue
            write(OUT / (arm + "-run.json"), dict(argv=argv, code=p.returncode, stdout=p.stdout, stderr=p.stderr))
            lines = [s for s in (p.stderr + "\n" + p.stdout).splitlines()
                     if s.startswith("FAIL:") or s == "Link menu passed"]
            want = (2, [BAD[arm]]) if arm in BAD else (0, ["Link menu passed"])
            if (p.returncode, lines) != want:
                failed.append(arm)
    if failed:
        raise RuntimeError(f"Native delegate check: {failed}")


if __name__ == "__main__":
    main()
