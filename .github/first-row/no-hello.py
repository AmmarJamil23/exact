"""What ran on this simulator when XCTest failed to connect?"""
import json
import os
from pathlib import Path
import re
import subprocess
import sys


def probe(*cmd):
    try:
        p = subprocess.run(cmd, text=True, capture_output=True, timeout=8)
        return p.returncode, p.stdout
    except subprocess.TimeoutExpired:
        return "timeout", ""


def startup(udid, child, out):
    def sim(*args):
        return probe("xcrun", "simctl", *args)

    out.mkdir()
    sampled = out.parent.parent / "xcode-sample.txt"
    report = {}
    rc, ps = probe("ps", "-p", child, "-o", "ppid=,comm=")
    parent, _, command = ps.strip().partition(" ")
    ours = not rc and parent == str(os.getppid()) and Path(command.strip()).name == "xcodebuild"
    report["sample"] = "child exited"
    if ours:
        report["sample"], _ = probe("sample", child, "1", "-file", sampled)
    if ours and sampled.exists():
        # Keep the stack of our own xcodebuild. Omit the process header.
        _, heading, body = sampled.read_text().partition("\nCall graph:\n")
        if heading:
            (out / sampled.name).write_text(body.split("\nTotal number", 1)[0])

    code, tasks = sim("spawn", udid, "launchctl", "list")
    report["launchctl"] = code
    names = "com.exact.touches.xctrunner org.example.rowvisit com.apple.testmanagerd com.apple.SpringBoard".split()
    for name in names:
        jobs = []
        report[name] = info = dict(jobs=jobs)
        for line in tasks.splitlines():
            match = re.fullmatch(r"\s*([\d-]+)\s+(-?\d+)\s+(.+?)\s*", line)
            if match and name in match[3]:
                jobs.append(dict(pid=match[1], status=int(match[2])))
        if name in names[:2]:
            status, _ = sim("get_app_container", udid, name, "app")
            info["container_exit"] = status
    report["screen"], _ = sim("io", udid, "screenshot", out / "phone.png")
    (out / "startup.json").write_text(json.dumps(report, indent=2))


if __name__ == "__main__":
    folder = Path(os.environ["RUNNER_TEMP"]) / "results"
    startup(sys.argv[1], sys.argv[2], folder / ("startup-" + sys.argv[2]))
