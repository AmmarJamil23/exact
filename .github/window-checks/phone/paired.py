"""Observe only the named Simulator window, when the host grants screen access."""
from contextlib import contextmanager
import gzip
import hashlib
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


@contextmanager
def host_window(name, dest):
    with TemporaryDirectory() as tmp, (dest/"capture.txt").open("xb") as stderr:
        window = Path(tmp)
        with sp.Popen([WINDOW, name], cwd=window, stdin=sp.PIPE, stdout=sp.PIPE, stderr=stderr) as proc:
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
