"""Run the row test and open the three release apps."""
import hashlib
import json
import os
import plistlib
import subprocess as sp
import sys
import time
import traceback
import uuid
from contextlib import contextmanager
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from appkit import RESULTS, archive, checkout, git, run

PINS = {
    "base": ("eafbb7f6b08bfcd9cae32f27bf21fb2c63148236", "afddf10a025ef6d4d4488348a5e4df46cbe2a328"),
    "fix": ("57f4cb59a90499a72c2568178e2e8f3a12b0492d", "80aca625a039be5712aff78de3f73856d9565842"),
}
OCR = HERE / "text"


def write(path, value):
    path.write_text(json.dumps(value, indent=2))


def cases():
    rows = (HERE / "rows.contract").read_text()
    old = 'margin="0 -20px 0 0"'
    if rows.count(old) != 3:
        raise ValueError("All three links must have the same margin")
    return {
        "paragraph": (HERE / "reflow.contract").read_text(),
        "rows": rows,
        "flat": rows.replace(old, 'margin="0"'),
    }


def build(folder, source):
    config = json.loads(Path("apps/hello/app.json").read_bytes())
    name = folder.name
    title = {"rows": "Meals", "flat": "Flat", "paragraph": "Brief"}[name]
    identifier = "org.example." + name
    config["name"] = config["short_name"] = config["app"]["name"] = title
    config["id"] = config["app"]["id"] = identifier
    file = folder / "app.contract"
    file.write_text(source)
    write(folder / "app.json", config)

    with (folder / "product.json").open("w") as f:
        args = ["target/debug/exact-apple-tool", "build", "simulator", "core",
                "--manifest-id", "--app", str(file)]
        write(folder / "command.json", args)
        run(*args, stdout=f)
    reply = json.loads((folder / "product.json").read_bytes())
    product = reply["result"]
    bundle = Path(product["bundle"]).resolve(strict=True)
    binary = Path(product["executable"]).resolve(strict=True)
    info = plistlib.loads((bundle / "Info.plist").read_bytes())
    if (info["CFBundleExecutable"] != binary.name or binary.parent != bundle
            or info["CFBundleIdentifier"] != identifier or product["identifier"] != identifier
            or product["executable_bytes"] != binary.stat().st_size):
        raise ValueError("Wrong app or executable")
    archive(bundle, folder)
    hashes = {str(p.relative_to(bundle)): hashlib.sha256(p.read_bytes()).hexdigest()
              for p in bundle.rglob("*") if p.is_file()}
    write(folder / "bundle.json", hashes)
    return bundle, identifier


CTL = ["xcrun", "simctl"]


@contextmanager
def iphone():
    pin = json.loads(Path("apple/tool/simulator-pin.json").read_bytes())
    device = sp.check_output([*CTL, "create", f"Preview {os.getpid()}",
                              pin["device_type"], pin["runtime"]], text=True).strip()
    uuid.UUID(device)
    try:
        write(RESULTS / "screen.json", {**pin, "device": device})
        run(*CTL, "bootstatus", device, "-b", timeout=360)
        yield device
    finally:
        run(*CTL, "delete", device, timeout=120)


def capture(device, folder, bundle, identifier):
    run(*CTL, "install", device, bundle)
    run(*CTL, "launch", device, identifier)
    # OCR establishes when the fixture's own text appears. Compare its look in the PNG.
    token = "item" if folder.name == "paragraph" else "kcal"
    deadline = time.monotonic() + 60
    image = folder / "screen.png"
    while True:
        run(*CTL, "io", device, "screenshot", image)
        words = sp.check_output([OCR, image], text=True)
        (folder / "text.txt").write_text(words)
        if token in words.lower():
            run(*CTL, "terminate", device, identifier)
            return
        if time.monotonic() >= deadline:
            raise TimeoutError(f"{token!r} never appeared. Last read: {words}")
        time.sleep(1)


def row_regression():
    name = "link_menu_tracks_the_opening_and_live_submenu"
    args = ["cargo", "test", "--locked", "-p", "exact-apple-tool", "--test",
            "native_bar_identifiers", name, "--", "--ignored", "--exact", "--show-output"]
    with (RESULTS / "test.txt").open("w") as f:
        run(*args, stdout=f)
    lines = (RESULTS / "test.txt").read_text().splitlines()
    if f"test {name} ... ok" not in lines:
        raise RuntimeError("The row test did not run")


def verify(rev, tree):
    if (git("rev-parse", "HEAD"), git("rev-parse", "HEAD^{tree}")) != (rev, tree) or git("status", "--porcelain"):
        raise RuntimeError("The checkout changed")


def main(label):
    rev, tree = PINS[label]
    RESULTS.mkdir()
    write(RESULTS / "revision.json", {"revision": rev, "tree": tree})
    checkout(rev)
    verify(rev, tree)
    errors = {}

    def attempt(name, operation, *args):
        print(name, flush=True)
        try:
            return operation(*args)
        except Exception:
            traceback.print_exc()
            errors[name] = traceback.format_exc()
            write(RESULTS / "failures.json", errors)

    run("cargo", "build", "--locked", "-p", "exact-apple-tool", "--bin", "exact-apple-tool")
    built = {}
    for name, source in cases().items():
        folder = RESULTS / name
        folder.mkdir()
        app = attempt(f"Build {name}", build, folder, source)
        if app:
            built[folder] = app

    if label == "fix":
        attempt("Row preview regression", row_regression)
    verify(rev, tree)
    if built:
        run("xcrun", "swiftc", HERE / "Text.swift", "-o", OCR)
        with iphone() as device:
            for folder, app in built.items():
                attempt(f"Open {folder.name}", capture, device, folder, *app)
    verify(rev, tree)
    if errors:
        raise RuntimeError(", ".join(errors))


if __name__ == "__main__":
    main(sys.argv[1])
