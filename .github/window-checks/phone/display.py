"""Hold each row on both builds of #6819 on the same iOS 27.1 Duo."""
import os
import plistlib
import shutil
import struct
import subprocess as sp
import time
import traceback
from contextlib import ExitStack
from pathlib import Path

from build import TEMP
from check import CTL, RESULTS, device_name, gestures, iphone, prepare_gestures, run, write
from paired import LAYERS, WINDOW, build, host_window, pack, viewer
from watch import fold_cover, hinge_tool, products, require, sha, verify_installed


def clock():
    return time.monotonic_ns(), time.time_ns()


def size(png):
    require(png.startswith(b'\x89PNG\r\n\x1a\n\0\0\0\rIHDR'), "Missing screen")
    return struct.unpack(">II", png[16:24])


def trial(device, flags, bounds, app, dest, variant, bundle):
    app_id = "org.example.rows"
    def container(kind):
        return Path(sp.check_output([*CTL, "get_app_container", device, app_id, kind], text=True).strip())

    def executable():
        return verify_installed(device, app, app_id)["Meals"]

    expected = sha((app/"Meals").read_bytes())
    dest.mkdir()
    run(*CTL, "install", device, app)
    try:
        require(executable() == expected, "Wrong installed binary")
        tmp = container("data")/"tmp"
        trace = tmp/"row-layers.tsv"
        require(not trace.exists(), "Stale trace")
        env = os.environ.copy()
        env.pop("TEST_RUNNER_ROW_PROBE", None)
        probe = None
        if variant == "layers":
            tmp.mkdir(exist_ok=True)
            path = tmp/LAYERS.name
            shutil.copy2(LAYERS, path)
            probe = sha(path.read_bytes())
            require(probe == sha(LAYERS.read_bytes()), "Wrong probe")
            env["TEST_RUNNER_ROW_PROBE"] = str(path)
        write(dest/"visit.json", dict(executable=expected, probe=probe, screen=bounds, started=clock()))
        try:
            with host_window(device_name(), dest, bundle):
                gestures(device, flags, folder=dest, first=True, film=False,
                         drive=lambda *a, **kw: run(*a, **kw, env=env, timeout=480))
        finally:
            receipt = dict(executable_after=executable(), observer_present=trace.exists())
            if trace.exists():
                receipt.update(pack(trace, dest/"layers.tsv.gz"))
                last, valid, ticks = "", True, 0
                with trace.open() as rows:
                    for last in rows:
                        valid &= not last.startswith("incomplete")
                        ticks += int(last.startswith("T\t"))
                receipt.update(ticks=ticks, complete=valid and ticks > 0 and last.startswith("E\t"))
            write(dest/"finished.json", receipt)
        require(receipt["executable_after"] == expected, "Executable changed")
        require(receipt["observer_present"] == bool(probe), "Wrong test condition")
        require(receipt.get("complete", True), "Partial layer trace")
    finally:
        run(*CTL, "uninstall", device, app_id)


def releases(arm):
    receipts = TEMP / arm / "files"
    receipts.mkdir(parents=True)
    apps = products(TEMP / f"{arm}.zip", os.environ[arm.upper()+"_SHA"], arm, receipts)
    shutil.copytree(receipts, RESULTS / arm)
    for path in apps.values():
        run("codesign", "--verify", "--strict", path)
    return apps


def full(device, flags, apps, out, film):
    ids = {app: plistlib.loads((app / "Info.plist").read_bytes())["CFBundleIdentifier"]
           for app in apps.values()}
    out.mkdir()

    def check(name):
        placed = {id: verify_installed(device, path, id) for path, id in ids.items()}
        write(out / f"{name}.json", placed)

    with ExitStack() as cleanup:
        for path, id in ids.items():
            run(*CTL, "install", device, path)
            cleanup.callback(run, *CTL, "uninstall", device, id)
        check("before")
        try:
            gestures(device, flags, folder=out, film=film,
                     drive=lambda *args, **kw: run(*args, timeout=900, **kw))
        finally:
            check("after")


def main():
    os.environ.pop("TEST_RUNNER_ROW_PROBE", None)
    apps = {arm: releases(arm) for arm in ("base", "trial")}
    build()
    prepare_gestures()
    hinge = hinge_tool()
    write(RESULTS / "observers.json", {p.name: sha(p.read_bytes()) for p in (LAYERS, WINDOW)})
    failures = {}
    with iphone("paired", "27.1", "iPhone-Duo") as device:
        window = viewer(device, RESULTS)
        flags = fold_cover(device, RESULTS, hinge)
        bounds = size((RESULTS / "cover.png").read_bytes())
        for i, mode in enumerate(("plain", "layers", "recorded", "six")):
            for arm in ("trial base" if i % 2 == 0 else "base trial").split():
                out = RESULTS / f"{arm}-{mode}"
                print(out.name, flush=True)
                try:
                    if mode in ("plain", "layers"):
                        trial(device, flags, bounds, apps[arm]["rows"], out, mode, window)
                    else:
                        full(device, flags, apps[arm], out, film=mode == "recorded")
                except Exception:
                    traceback.print_exc()
                    failures[out.name] = traceback.format_exc()
                write(RESULTS / "failures.json", failures)
    if failures:
        raise RuntimeError(", ".join(failures))


if __name__ == "__main__":
    main()
