"""Open the three release apps on the reported runtimes and record each row gesture."""
import hashlib
import json
import os
import plistlib
import subprocess as sp
import shutil
import signal
import sys
import time
import traceback
import uuid
from contextlib import contextmanager, nullcontext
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


CTL = [os.environ["SIMCTL_TOOL"]] if "SIMCTL_TOOL" in os.environ else ["xcrun", "simctl"]


def device_name():
    return f"Rows {os.environ.get('GITHUB_RUN_ID', 'test')} {os.getpid()}"


@contextmanager
def iphone(name, version, device_type="iPhone-17"):
    pin = {"runtime": "com.apple.CoreSimulator.SimRuntime.iOS-" + version.replace(".", "-"),
           "device_type": "com.apple.CoreSimulator.SimDeviceType." + device_type}
    device = sp.check_output([*CTL, "create", device_name(),
                              pin["device_type"], pin["runtime"]], text=True).strip()
    uuid.UUID(device)
    try:
        write(RESULTS / f"{name}-screen.json", {**pin, "device": device})
        run(*CTL, "bootstatus", device, "-b", timeout=360)
        yield device
    finally:
        try:
            sp.run([*CTL, "shutdown", device], timeout=120, check=False)
        finally:
            run(*CTL, "delete", device, timeout=240)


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


PROJECT = HERE / "ui/Observe.xcodeproj"
XCODE = ["xcodebuild", "-project", PROJECT, "-scheme", "Observe", "-derivedDataPath", HERE / "build",
         "-parallel-testing-enabled", "NO", "ARCHS=arm64", "CODE_SIGNING_ALLOWED=NO"]


def prepare_gestures():
    shutil.copytree("apple/tool/tests/dialog_access/Observe.xcodeproj", PROJECT)
    shutil.copy2(HERE / "Observe.swift", PROJECT.parent)
    run(*XCODE, "-destination", "generic/platform=iOS Simulator", "build-for-testing", "-quiet")
    return True


@contextmanager
def movie(device, flags, video):
    with sp.Popen([*CTL, "io", device, "recordVideo", *flags, video]) as recording:
        try:
            yield
        finally:
            recording.send_signal(signal.SIGINT)
            recording.wait(timeout=60)
    if video.stat().st_size == 0:
        raise ValueError("Missing continuous recording")


def gestures(device, flags=(), *, folder=RESULTS, first=False, film=True, drive=run):
    result = HERE / (folder.name + ".xcresult")
    log = folder / "gestures.txt"
    selection = ["-only-testing:Observe/Preview/testActive"] if first else []
    recording = movie(device, flags, folder / "press.mp4") if film else nullcontext()
    try:
        with recording, log.open("w") as f:
            drive(*XCODE, "-destination", f"id={device}", "-resultBundlePath", result,
                  *selection, "test-without-building", stdout=f, stderr=sp.STDOUT)
    finally:
        if result.exists():
            run("xcrun", "xcresulttool", "export", "attachments", "--path", result,
                "--output-path", folder / "presses")
    check_visits(log.read_text(), first)


def check_visits(log, first=False):
    for prefix in ("",) if first else ("", "Flat"):
        for row in ("Active",) if first else ("Active", "Opacity", "Plain"):
            marker = f".Preview test{prefix}{row}]' passed ("
            if not any(line.startswith("Test Case '-[") and marker in line for line in log.splitlines()):
                raise ValueError(f"Missing {prefix}{row} test")


def markdown_runtime():
    preferred = "com.apple.CoreSimulator.SimRuntime.iOS-27-3"

    def installed():
        info = json.loads(sp.check_output([*CTL, "list", "runtimes", "-j"]))
        write(RESULTS / "runtimes.json", info)
        return any(row["identifier"] == preferred and row.get("isAvailable") is True
                   for row in info["runtimes"])

    if not installed():
        try:
            with (RESULTS / "platform.txt").open("w") as f:
                env = {**os.environ, "DEVELOPER_DIR": "/Applications/Xcode_27.3.app/Contents/Developer"}
                run("xcodebuild", "-downloadPlatform", "iOS", "-buildVersion", "27.3",
                    "-architectureVariant", "arm64", env=env, stdout=f, stderr=sp.STDOUT, timeout=600)
        except (sp.CalledProcessError, sp.TimeoutExpired):
            traceback.print_exc()
    if installed():
        return "27.3"
    print("::warning::iOS 27.3 is unavailable. Capture the paragraph on 27.2 and record the difference.")
    return "27.2"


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

    ui = attempt("Build the gesture tests", prepare_gestures)
    run("cargo", "build", "--locked", "-p", "exact-apple-tool", "--bin", "exact-apple-tool")
    built = {}
    for name, source in cases().items():
        folder = RESULTS / name
        folder.mkdir()
        app = attempt(f"Build {name}", build, folder, source)
        if app:
            built[folder] = app

    verify(rev, tree)
    run("xcrun", "swiftc", HERE / "Text.swift", "-o", OCR)

    def visit_rows():
        rows = {path: app for path, app in built.items() if path.name != "paragraph"}
        if rows:
            with iphone("menu", "27.1") as device:
                for path, app in rows.items():
                    attempt(f"Open {path.name}", capture, device, path, *app)
                if ui and len(rows) == 2:
                    gestures(device)

    def paragraph(path):
        with iphone("paragraph", markdown_runtime()) as device:
            capture(device, path, *built[path])

    attempt("Open the row menu", visit_rows)
    if RESULTS / "paragraph" in built:
        attempt("Open the paragraph", paragraph, RESULTS / "paragraph")
    verify(rev, tree)
    if errors:
        raise RuntimeError(", ".join(errors))


if __name__ == "__main__":
    main(sys.argv[1])
