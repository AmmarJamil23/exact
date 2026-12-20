"""Keep only the test's named, checked screens."""
from contextlib import contextmanager
from pathlib import Path
import json, re, shutil, signal, subprocess as sp, time
from cold import SIM
from receipts import read, sha, write


def photos(unit, result, visit, dest):
    want = {"Notes-" + json.loads(step[5:])["name"] for step in visit.steps if step.startswith("book ")}
    pictures(unit, result, want, dest)


def pictures(unit, result, want, dest):
    assert all(name not in {"", ".", ".."} and Path(name).name == name for name in want)
    export = result.parent / "images"
    read("xcrun", "xcresulttool", "export", "attachments", "--path", result, "--output-path", export)
    seen = {}
    for case in json.loads((export/"manifest.json").read_bytes()):
        for mark in case["attachments"]:
            name = re.sub(r"_\d+_[\w-]{36}(?:\.png)?$", "", mark["suggestedHumanReadableName"])
            if name not in want:
                continue
            file = mark["exportedFileName"]
            assert Path(file).name == file and re.fullmatch(r"[A-Fa-f0-9-]+\.png", file)
            assert not mark["isAssociatedWithFailure"] and mark["deviceId"]==unit
            original = export/file
            with original.open("rb") as f:
                assert f.read(8)==b"\x89PNG\r\n\x1a\n"
            image = dest / f"{name}.png"
            assert name not in seen and not image.exists()
            shutil.copyfile(original, image)
            seen[name]=dict(when=mark["timestamp"], sha256=sha(image))
    assert seen.keys()==want
    write(dest/"screens.json",seen)


@contextmanager
def record(unit, scratch, out):
    movie = scratch / "visit.mp4"
    cmd = [*SIM, "io", unit, "recordVideo", "--codec", "h264", str(movie)]
    with (scratch / "record.log").open("xb") as log:
        start = time.time()
        proc = sp.Popen(cmd, stdout=log, stderr=sp.STDOUT)
        try:
            try:
                proc.wait(timeout=2)
                raise RuntimeError("recorder exited before the test")
            except sp.TimeoutExpired:
                pass
            yield
            assert proc.poll() is None, "recording stopped during the test"
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGINT)
                try:
                    proc.wait(timeout=60)
                except sp.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                    raise
    assert proc.returncode in (0, 130, -signal.SIGINT) and movie.stat().st_size
    shutil.copyfile(movie, out / movie.name)
    write(out/"movie.json", dict(command=cmd, start=start, end=time.time(), exit=proc.returncode, video=sha(movie)))
