"""Compare XCTest's app snapshots to the screen during the same long press."""
import os
from pathlib import Path
import struct
import subprocess as sp
import time
import traceback

from check import CTL, RESULTS, gestures, iphone, prepare_gestures, run, write
from watch import fold_cover, hinge_tool, products, require, sha


def clock():
    return time.monotonic_ns(), time.time_ns()


def size(png):
    require(png.startswith(b'\x89PNG\r\n\x1a\n\0\0\0\rIHDR'), "Missing screen")
    return struct.unpack(">II", png[16:24])


def observe(args, options, folder, screenshot, bounds):
    """Sample only while xcodebuild owns this visit. Keep both clocks for each frame."""
    front = folder / "display"
    front.mkdir()
    frames = []
    deadline = time.monotonic() + 360
    pending = front / "pending.png"
    with sp.Popen(args, **options) as test:
        try:
            while test.poll() is None:
                if time.monotonic() > deadline:
                    raise TimeoutError("Visit took longer than six minutes")
                start = clock()
                sp.run([*screenshot, pending], capture_output=True, timeout=60, check=True)
                end = clock()
                pixel_file = pending.read_bytes()
                require(size(pixel_file) == bounds, "Wrong display")
                digest = sha(pixel_file)
                final = front / (digest + ".png")
                if final.exists():
                    pending.unlink()
                else:
                    pending.rename(final)
                frames.append(dict(start=start, end=end, sha256=digest))
                time.sleep(0.15)
        finally:
            if test.poll() is None:
                test.terminate()
                try:
                    test.wait(timeout=30)
                except sp.TimeoutExpired:
                    test.kill()
            write(front / "samples.json", frames)
        if test.returncode:
            raise sp.CalledProcessError(test.returncode, args)
    require(frames, "No samples during the visit")


def main():
    RESULTS.mkdir()
    prepare_gestures()
    apps = {}
    for label in ("base", "fix"):
        temp = Path(os.environ["RUNNER_TEMP"])
        receipts = RESULTS / label
        receipts.mkdir()
        # Keep the verified app files out of this run's recording artifact.
        dst = temp / label / "receipts"
        dst.mkdir(parents=True)
        bundles = products(temp / (label+".zip"), os.environ[label.upper()+"_SHA"], label, dst)
        for path in dst.iterdir():
            path.rename(receipts / path.name)
        apps[label] = bundles["rows"]
        run("codesign", "--verify", "--strict", apps[label])

    errors = {}
    helper = hinge_tool()
    with iphone("paired", "27.1", "iPhone-Duo") as device:
        flags = fold_cover(device, RESULTS, helper)
        bounds = size((RESULTS / "cover.png").read_bytes())
        require(bounds[0] < bounds[1], "Cover is sideways")
        read = [*CTL, "io", device, "screenshot", *flags]
        trials = [("fix", False), ("base", True), ("base", False), ("fix", True)]
        app_id = "org.example.rows"
        for label, film in trials:
            folder = RESULTS / (label + ("-recorded" if film else "-screenshots"))
            folder.mkdir()
            try:
                app = apps[label]
                run(*CTL, "install", device, app)
                try:
                    path = sp.check_output([*CTL, "get_app_container", device, app_id, "app"], text=True)
                    installed = Path(path.strip())
                    digest = sha((installed / "Meals").read_bytes())
                    require(digest == sha((app / "Meals").read_bytes()), "Wrong installed binary")
                    write(folder / "visit.json", dict(executable_sha256=digest, screen=bounds, started=clock()))
                    gestures(device, flags, folder=folder, first=True, film=film,
                             drive=lambda *a, **kw: observe(a, kw, folder, read, bounds))
                finally:
                    run(*CTL, "uninstall", device, app_id)
            except Exception:
                errors[folder.name] = traceback.format_exc()

    write(RESULTS / "failures.json", errors)
    require(not errors, list(errors))


if __name__ == "__main__":
    main()
