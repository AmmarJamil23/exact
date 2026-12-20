"""Run the repository's calendar test, including its seeded wrong selection."""
from contextlib import contextmanager
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess as sp
import sys
import time
import uuid

from capture import PIN, logged, read, sha, write

BASE = "5e712c4fd6ce2c32e5fa7b9981c59532a8ac39fb d68ede2d5a58e80c1618d5d3e74d5eb4932d1b5a"
CASE = "empty_day_is_unselected_until_chosen"
SIM = ("xcrun", "simctl")
MODEL = Path("apple/tool/simulator-pin.json")


@contextmanager
def checkout(label, runtime, out):
    read("git", "switch", "--detach", label.split()[0])
    assert read("git", "log", "-1", "--format=%H %T") == label
    assert not read("git", "status", "--porcelain")
    before = MODEL.read_bytes()
    phone = json.loads(before)
    stock = "com.apple.CoreSimulator.SimRuntime.iOS-26-5"
    assert phone["runtime"] == stock
    try:
        rid = stock.replace("26-5", runtime.replace(".", "-"))
        if rid != stock:
            # The extra 27.2 trial changes only the test phone's OS.
            phone["runtime"] = rid
            MODEL.write_bytes(before.replace(stock.encode(), rid.encode()))
            assert json.loads(MODEL.read_bytes()) == phone
        changes = read("git", "diff")
        write(out / "revision.json", dict(pin=label, phone=phone, diff=changes))
        yield phone
        assert changes == read("git", "diff")
    finally:
        MODEL.write_bytes(before)
    assert not read("git", "status", "--porcelain")


def app_log(sim, start, result):
    # Keep only this synthetic app's messages from this simulator.
    date = datetime.fromtimestamp(start, timezone.utc).strftime("%Y-%m-%d %H:%M:%S+0000")
    cmd = [*SIM, "spawn", sim, "log", "show", "--start", date, "--info",
           "--style", "json", "--predicate",
           'process == "Calendar" AND processImagePath ENDSWITH "/Calendar.app/Calendar"']
    try:
        proc = sp.run(cmd, capture_output=True, timeout=120, text=True, check=True)
        records = json.loads(proc.stdout)
        keys = ("timestamp", "processID", "subsystem", "category", "eventMessage")
        keep = []
        for event in records:
            if event.get("processImagePath", "").endswith("/Calendar.app/Calendar"):
                keep.append({k: event[k] for k in keys if k in event})
        write(result, dict(messages=keep, omitted=len(records)-len(keep)))
    except (sp.SubprocessError, ValueError) as err:
        write(result, dict(error=str(err), reason=getattr(err, "stderr", None)))


def check_arm(label, sim, pin, runtime, folder):
    folder.mkdir()
    with checkout(label, runtime, folder) as model:
        assert model == pin
        path = folder / "compile.log"
        logged(path, "cargo", "test", "--locked", "-p", "exact-apple-tool",
               "--test", "date_picker", "--no-run", "--message-format=json", timeout=2400)
        cargo = (json.loads(line) for line in path.read_text().splitlines() if line.startswith("{"))
        binary, = [Path(m["executable"]) for m in cargo if m.get("reason") == "compiler-artifact"
                   and m["target"]["name"] == "date_picker" and m["executable"]]
        args = [binary, "--exact", "--test-threads=1", "--ignored", CASE, "--show-output"]
        start = time.time()
        try:
            with (folder / "calendar.txt").open("xb") as log:
                rc = sp.run(args, env=dict(os.environ, EXACT_TEST_BOOTED_SIMULATOR=sim),
                            stdout=log, stderr=sp.STDOUT, timeout=420).returncode
        finally:
            app_log(sim, start, folder / "messages.json")
        text = (folder / "calendar.txt").read_text()
        ok = rc == 0 and "test result: ok. 1 passed; 0 failed" in text
        processes = re.findall(r"(org\.exact\.calendar\.test-\d+): (\d+)\s*$", text, re.M)
        write(folder / "outcome.json", dict(binary=sha(binary), case=CASE, exit=rc,
              passed=ok, launches_in_output=processes, started=start, finished=time.time()))
        missed = (rc != 0 and bool(processes) and "1 failed;" in text
                  and "Calendar checks passed" not in text and "Unexpected selected day" not in text)
        return dict(passed=ok, launched_without_result=missed)


def main():
    runtime, temp = sys.argv[1:]
    assert runtime in ("26.5", "27.2")
    out = Path(temp).resolve() / "calendar-results"
    out.mkdir()
    xcode = read("xcodebuild", "-version")
    assert xcode.splitlines()[0] == f"Xcode {runtime}"
    base = json.loads(read("git", "show", f"{BASE.split()[0]}:{MODEL}"))
    base["runtime"] = base["runtime"].replace("26-5", runtime.replace(".", "-"))
    oslist = json.loads(read(*SIM, "list", "runtimes", "-j"))["runtimes"]
    target, = [os for os in oslist if os["identifier"] == base["runtime"] and os["isAvailable"]]
    write(out / "host.json", dict(xcode=xcode, runtime=target, machine=read("uname", "-m"), mac=read("sw_vers")))
    udid = read(*SIM, "create", "Calendar checks " + uuid.uuid4().hex, base["device_type"], base["runtime"])
    uuid.UUID(udid)
    try:
        logged(out / "boot.log", *SIM, "bootstatus", udid, "-b", timeout=600)
        stock = check_arm(BASE, udid, base, runtime, out / "base")
        scene = check_arm(PIN, udid, base, runtime, out / "scene")
        write(out / "comparison.json", dict(stock=stock, scene=scene))
        assert scene["passed"], scene
        assert stock["passed"] or runtime == "27.2" and stock["launched_without_result"], stock
    finally:
        logged(out / "delete.log", *SIM, "delete", udid, timeout=240)


if __name__ == "__main__":
    main()
