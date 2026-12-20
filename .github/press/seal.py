"""Seal matched release builds, including an app that does not use button metrics."""
from contextlib import contextmanager
import json, os, sys
from pathlib import Path

from build import build
from capture import logged, read, sha, write

PINS = {
    "stock": "2397b55c33eb2cefc5267d9db2174c81aa0b9c63 307e7c09a924a7a3fc526bd5eaf50d7a228411a7",
    "fixed": "1e9bed617c8bfdd801c4186fda60753ceb38077a 5ccbffcbfb5c3775b9a6568035f03ad48d377ecb"
}
HERE = Path(__file__).resolve().parent
TEMP = Path(os.environ["RUNNER_TEMP"]).resolve()
SOURCE = TEMP / "app-source"
RESULTS = TEMP / "button-builds"
APPS = {"actions": HERE, "hello": Path("apps/hello")}


def clean(arm):
    assert Path.cwd() == SOURCE and SOURCE.is_dir()
    assert read("git", "log", "-1", "--format=%H %T") == PINS[arm]
    assert not read("git", "status", "--porcelain")


@contextmanager
def product(arm, out):
    assert not SOURCE.exists() and not SOURCE.is_symlink()
    logged(out / "checkout.log", "git", "worktree", "add", "--detach", SOURCE,
           PINS[arm].split()[0], timeout=900)
    lab = Path.cwd()
    os.chdir(SOURCE)
    os.environ.update(EXACT=str(SOURCE), CARGO_TARGET_DIR=str(SOURCE / "target"))
    try:
        clean(arm)
        assert not Path("target").exists()
        yield
    finally:
        clean(arm)
        os.chdir(lab)
        logged(out / "close.log", "git", "worktree", "remove", SOURCE, timeout=600)


def seal(arm):
    out = RESULTS / arm
    out.mkdir()
    with product(arm, out):
        logged(out / "bun.log", "bun", "install", "--frozen-lockfile", timeout=300)
        logged(out / "fetch.log", "cargo", "fetch", "--locked", timeout=900)
        path = out / "tools.log"
        logged(path, "cargo", "build", "--locked", "--offline", "-p", "exact-apple-tool",
               "--message-format=json", timeout=2400)
        units = [json.loads(s) for s in path.read_text().splitlines() if s.startswith("{")]
        units = [u for u in units if u.get("reason") == "compiler-artifact"]
        assert units and all(u["fresh"] is False for u in units)
        bin, = [Path(u["executable"]) for u in units
                if u["target"]["name"] == "exact-apple-tool" and u["executable"]]
        assert bin.samefile("target/debug/exact-apple-tool")
        write(out / "source.json", dict(pin=PINS[arm], units=len(units), tool=sha(bin),
              metrics=sha(Path("apple/glass/ButtonMetrics.swift")), test=sha(HERE / "ios_admission.rs")))

        os.environ["TAP_APP"] = str(HERE)
        test = Path("apple/tool/tests/admit_buttons.rs")
        data = (HERE / "ios_admission.rs").read_bytes()
        with test.open("xb") as f:
            f.write(data)
        try:
            path = out / "admission.log"
            logged(path, "cargo", "test", "--locked", "--offline", "-p", "exact-apple-tool",
                   "--test", "admit_buttons", timeout=1800)
            assert "test result: ok. 1 passed; 0 failed; 0 ignored;" in path.read_text()
        finally:
            assert test.read_bytes() == data
            test.unlink()

        for label, app in APPS.items():
            folder = out / label
            folder.mkdir()
            clean(arm)
            build(app, folder)
            reply = json.loads((folder / "product.json").read_bytes())["result"]
            binary, bundle = Path(reply["executable"]), Path(reply["bundle"])
            assert SOURCE in bundle.resolve().parents
            selected = bundle.parent / "Links.swift"
            uses = selected.is_file() and b"ButtonEnvironment.install(" in selected.read_bytes()
            write(folder / "selection.json", dict(usesMetrics=uses,
                  architectures=read("lipo", "-archs", binary),
                  build=read("xcrun", "vtool", "-show-build", binary)))
            assert uses == (label == "actions"), label


def compare(old, new):
    def pairs(file):
        return (json.loads((p / file).read_bytes()) for p in (old, new))
    for file in ("app.json", "app.contract"):
        assert (old / file).read_bytes() == (new / file).read_bytes()
    a, b = pairs("product.json")
    stock, fixed = pairs("bundle.json")
    assert set(stock) == set(fixed)
    changed = [k for k, v in fixed.items() if v != stock[k]]
    plans = {k: v for k, v in stock.items() if k.endswith(".plan")}
    assert plans and not set(changed).intersection(plans)
    return dict(changed=changed, plans=plans,
                bytes=[a["result"]["executable_bytes"], b["result"]["executable_bytes"]])


if __name__ == "__main__":
    action, = sys.argv[1:]
    if action == "compare":
        paired = {}
        for label in APPS:
            folders = [RESULTS / arm / label for arm in ("stock", "fixed")]
            for folder in folders:
                check = json.loads((folder / "selection.json").read_bytes())
                assert check["architectures"] == "arm64" and "IOSSIMULATOR" in check["build"]
            paired[label] = compare(*folders)
        write(RESULTS / "comparison.json", paired)
        assert not paired["hello"]["changed"]
        assert "Buttons" in paired["actions"]["changed"]
    else:
        assert action in PINS
        seal(action)
