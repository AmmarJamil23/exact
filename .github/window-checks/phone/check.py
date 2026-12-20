"""Set up a fresh phone and check that XCTest ran every requested case."""
import json
import os
import subprocess as sp
import shutil
import signal
import sys
import uuid
from contextlib import contextmanager, nullcontext
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from appkit import RESULTS, archive, checkout, git, run


def write(path, value):
    path.write_text(json.dumps(value, indent=2))


def cases():
    rows = (HERE / "rows.contract").read_text()
    old = 'margin="0 -20px 0 0"'
    if rows.count(old) != 3:
        raise ValueError("All three links must have the same margin")
    return {
        "rows": rows,
        "flat": rows.replace(old, 'margin="0"'),
    }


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
    six = [prefix + row for prefix in ("", "Flat") for row in ("Active", "Opacity", "Plain")]
    for case in ["Active"] if first else six + ["Sheet", "Flow", "Drag", "ButtonPush", "Hello"]:
        marker = f".Preview test{case}]' passed ("
        passed = [s for s in log.splitlines() if s.startswith("Test Case '-[") and marker in s]
        if len(passed) != 1:
            raise ValueError(f"Expected one passing {case} test")


def verify(rev, tree):
    if (git("rev-parse", "HEAD"), git("rev-parse", "HEAD^{tree}")) != (rev, tree) or git("status", "--porcelain"):
        raise RuntimeError("The checkout changed")
