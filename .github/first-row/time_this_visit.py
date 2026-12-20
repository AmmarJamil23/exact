"""Profile one visit to a timetable while the app stays in the same process."""
from ctypes import CDLL, byref, c_int, c_char_p, POINTER
from pathlib import Path
import json
import os
import select
import signal
import subprocess as sp
import sys
import tempfile
import time
import uuid

from time_profile import samples, tables, xml

identity, phone, output, symbols = sys.argv[1:]
identity = json.loads(identity)
image = json.loads(Path(symbols).read_bytes())
pid = identity["pid"]
assert type(pid) is int and pid > 1 and str(uuid.UUID(phone)).lower() == phone.lower()
data = {"app": identity, "simulator": phone, "app_uuid": image["uuid"], "times": {}}


def stamp(name):
    data["times"][name] = [str(time.monotonic_ns()), str(time.time_ns()), str(time.monotonic_ns())]


def unchanged():
    probe = [Path(__file__).parent / "inspect", str(pid)]
    got = sp.check_output(probe, text=True, timeout=10, stderr=sp.DEVNULL)
    assert got.splitlines() == [identity["born"], identity["path"]]


def record(folder):
    assert folder.resolve().parent == Path(os.environ["RUNNER_TEMP"]).resolve()
    trace = folder / "first.trace"
    ready = "org.example.rowvisit." + uuid.uuid4().hex
    args = ["xcrun", "xctrace", "record", "--device", phone, "--attach", str(pid),
            "--template", "Time Profiler", "--time-limit", "45s", "--output", str(trace),
            "--notify-tracing-started", ready]
    data["command"] = args
    changed, token = c_int(), c_int()
    notify = CDLL("/usr/lib/system/libsystem_notify.dylib")
    notify.notify_register_check.argtypes = [c_char_p, POINTER(c_int)]
    notify.notify_check.argtypes = [c_int, POINTER(c_int)]
    notify.notify_cancel.argtypes = [c_int]
    assert notify.notify_register_check(ready.encode(), byref(token)) == 0
    try:
        unchanged()
        assert notify.notify_check(token, byref(changed)) == 0
        last = time.time_ns()
        assert notify.notify_check(token, byref(changed)) == 0 and not changed.value
        log = folder / "record.log"
        with log.open("xb") as f:
            stamp("start")
            p = sp.Popen(args, stdout=f, stderr=f, stdin=sp.DEVNULL)
            try:
                deadline = time.monotonic() + 80
                while p.poll() is None and time.monotonic() < deadline:
                    before = time.time_ns()
                    assert notify.notify_check(token, byref(changed)) == 0
                    if changed.value:
                        stamp("recording")
                        data["last_negative_poll_ns"] = str(last)
                        break
                    last = before
                    time.sleep(0.01)
                if "recording" not in data["times"]:
                    return False
                print("ready", flush=True)
                fds, _, _ = select.select([sys.stdin], [], [], 65)
                if not fds or sys.stdin.readline().strip() != "finish":
                    return False
                stamp("finish_requested")
            finally:
                if p.poll() is None:
                    p.send_signal(signal.SIGINT)
                try:
                    data["exit"] = p.wait(timeout=130)
                except sp.TimeoutExpired:
                    p.kill()
                    data["killed"] = p.wait(timeout=20)
                stamp("ended")
                # Leave Instruments' raw diagnostics and trace outside the public artifact.
                message = log.read_text(errors="replace").lower()
                labels = ("permission", "denied", "not running", "simulator", "unsupported",
                          "no device", "unknown", "not found", "not support", "locked",
                          "timed out", "process", "attach", "usage", "invalid", "saving",
                          "not allowed", "privilege", "failed", "template", "notification")
                data["record_log_mentions"] = [k for k in labels if k in message]
    finally:
        notify.notify_cancel(token)

    unchanged()
    if data.get("exit") != 0:
        return False
    stamp("reading_toc")
    data["toc"] = tables(xml(trace, "--toc"), pid)
    if "time-profile" not in data["toc"]["tables"]:
        return False
    stamp("reading_stacks")
    rows = samples(xml(trace, "--xpath",
        '/trace-toc/run[@number="1"]/data/table[@schema="time-profile"]'), pid)
    unchanged()
    data.update(counts=rows["counts"], columns=rows["columns"])
    ours = [item for item in rows["images"] if item[0] == Path(identity["path"]).name]
    if not ours or any(not i[1] or uuid.UUID(i[1]) != uuid.UUID(image["uuid"]) for i in ours):
        data["confirmed_image"] = False
        return False
    data["confirmed_image"] = True
    stamp("exported")
    data["time_profile"] = rows
    return True


passed = False
try:
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as tmp:
        passed = record(Path(tmp))
except Exception as error:
    data["failure"] = type(error).__name__
finally:
    data["complete"] = passed
    with (Path(output) / "profile.json").open("x") as f:
        json.dump(data, f, separators=(",", ":"))
sys.exit(not passed)
