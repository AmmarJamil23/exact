"""Compare XCTest's app snapshots to the screen during the same long press."""
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import time
import traceback

from check import CTL, RESULTS, gestures, iphone, prepare_gestures, run, write
from watch import fold_cover, hinge_tool, products, require, sha


from paired import LAYERS, WINDOW, build, host_window, pack
from check import device_name


def clock():
    return time.monotonic_ns(), time.time_ns()


def size(png):
    require(png.startswith(b'\x89PNG\r\n\x1a\n\0\0\0\rIHDR'), "Missing screen")
    return struct.unpack(">II", png[16:24])


def trial(device, flags, bounds, app, dest, variant):
    app_id = "org.example.rows"
    def container(kind):
        return Path(sp.check_output([*CTL, "get_app_container", device, app_id, kind], text=True).strip())

    def executable():
        return sha((container("app")/"Meals").read_bytes())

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
            with host_window(device_name(), dest):
                gestures(device, flags, folder=dest, first=True, film=variant == "recorded",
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


def main():
    RESULTS.mkdir()
    build()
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
    write(RESULTS/"measuring-tools.json", {p.name: sha(p.read_bytes()) for p in (LAYERS, WINDOW)})
    with iphone("paired", "27.1", "iPhone-Duo") as device:
        # Bring forward only this runner's synthetic phone.
        simulator = Path(os.environ["DEVELOPER_DIR"])/"Applications/Simulator.app"
        run("open", "-a", simulator, "--args", "-CurrentDeviceUDID", device)
        flags = fold_cover(device, RESULTS, helper)
        bounds = size((RESULTS / "cover.png").read_bytes())
        require(bounds[0] < bounds[1], "Cover is sideways")
        for variant in ("plain", "layers", "recorded"):
            for arm in ("fix base" if variant == "plain" else "base fix").split():
                dest = RESULTS / f"{arm}-{variant}"
                try:
                    print(dest.name, flush=True)
                    trial(device, flags, bounds, apps[arm], dest, variant)
                except Exception:
                    traceback.print_exc()
                    errors[dest.name] = traceback.format_exc()
                write(RESULTS/"failures.json", errors)

    require(not errors, list(errors))


if __name__ == "__main__":
    main()
