"""Observe only the named Simulator window, when the host grants screen access."""
from contextlib import contextmanager
import gzip
import hashlib
import os
import plistlib
from pathlib import Path
import select
import shutil
import subprocess as sp
from tempfile import TemporaryDirectory

from check import HERE, run, write
from watch import require

WINDOW = HERE / "row-window"
LAYERS = HERE / "layers.dylib"


def build():
    def clang(sdk, opts, frameworks):
        command = ["xcrun", "--sdk", sdk]
        sysroot = sp.check_output([*command, "--show-sdk-path"], text=True).strip()
        libraries = [arg for name in frameworks.split() for arg in ("-framework", name)]
        run(*command, "clang", "-isysroot", sysroot, "-fobjc-arc", "-fblocks", "-O2", *opts, *libraries)

    clang("macosx", ["-mmacosx-version-min=15.0", HERE/"Window.m", "-o", WINDOW],
          "AppKit ScreenCaptureKit CoreGraphics CoreMedia CoreVideo")
    clang("iphonesimulator", ["-target", "arm64-apple-ios27.1-simulator", "-dynamiclib",
                              HERE/"Layers.m", "-o", LAYERS], "UIKit QuartzCore CoreGraphics Foundation")
    for exe in (WINDOW, LAYERS):
        run("codesign", "-f", "-s", "-", exe)
        run("codesign", "--verify", "--strict", exe)


def digest(stream):
    result = hashlib.sha256()
    while block := stream.read(1 << 20):
        result.update(block)
    return result.hexdigest()


def pack(src, dest):
    with src.open("rb") as a, gzip.open(dest, "xb", compresslevel=3) as b:
        shutil.copyfileobj(a, b, 1 << 20)
    with src.open("rb") as a, gzip.open(dest, "rb") as b:
        original = digest(a)
        require(digest(b) == original, f"{src.name} did not round trip")
    return dict(bytes=src.stat().st_size, sha256=original)


def viewer(device, dest):
    url = f"devices://device/open?id={device}"
    info = {}
    try:
        def command(*args):
            return sp.run(args, check=True, capture_output=True, text=True, timeout=30).stdout.strip()
        developer = Path(os.environ.get("DEVELOPER_DIR") or command("xcode-select", "-p")).resolve()
        if developer.suffix == ".app":
            developer /= "Contents/Developer"
        info["developer"] = str(developer)
        candidates = (base / "Applications" / name
                      for name in ("DeviceHub.app", "Devices.app", "Simulator.app")
                      for base in (developer.parent, developer))
        selected = next((app for app in candidates if app.is_dir()), None)
        info["source"] = "selected Xcode" if selected else "default device link handler"
        app = selected or Path(command(WINDOW, "--resolve", url))
        info["path"] = str(app)
        if app.name.lower().replace(" ", "") not in ("devicehub.app", "devices.app", "simulator.app"):
            return None
        command("codesign", "--verify", "-R", "=anchor apple", app)
        plist = plistlib.loads((app/"Contents/Info.plist").read_bytes())
        info["build"] = plist.get("CFBundleVersion")
        bundle = plist["CFBundleIdentifier"]
        require(bundle, "Missing viewer ID")
        info["bundle"] = bundle
        command("open", "-a", app, url)
        return bundle
    except (sp.SubprocessError, OSError, ValueError, KeyError) as error:
        info["error"] = str(error)
        if isinstance(error, sp.CalledProcessError):
            info["stderr"] = error.stderr
        return None
    finally:
        write(dest/"viewer.json", info)


@contextmanager
def host_window(name, dest, bundle):
    if bundle is None:
        write(dest/"capture.json", dict(skipped=True, reason="No viewer. See viewer.json."))
        yield
        return
    with TemporaryDirectory() as tmp, (dest/"capture.txt").open("xb") as stderr:
        window = Path(tmp)
        with sp.Popen([WINDOW, name, bundle], cwd=window, stdin=sp.PIPE, stdout=sp.PIPE, stderr=stderr) as proc:
            ready = False
            skipped = False
            try:
                if select.select([proc.stdout], [], [], 40)[0]:
                    ready = proc.stdout.readline() == b"ready\n"
                    skipped = not ready and proc.wait(timeout=5) == 77
                yield
            finally:
                try:
                    proc.communicate(b"\n", timeout=20)
                except sp.TimeoutExpired:
                    proc.kill()
                    proc.communicate()
                result = dict(ready=ready, skipped=skipped, code=proc.returncode)
                log = window/"window.tsv"
                raw = window/"window.bgra"
                if log.exists():
                    shutil.copyfile(log, dest/log.name)
                if raw.exists():
                    result.update(pack(raw, dest/"window.bgra.gz"))
                if log.exists() and result.get("bytes"):
                    header, *frames = log.read_text().splitlines()
                    w, h = map(int, header.split()[1:3])
                    result["bytes_match"] = bool(frames) and int(frames[-1].split()[1])*w*h*4 == result["bytes"]
                write(dest/"capture.json", result)
                require(skipped or (ready and proc.returncode == 0 and result.get("bytes_match")),
                        "Window capture incomplete")
