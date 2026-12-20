"""Check that the real button test catches stale traits and that the calendar still works."""
from contextlib import ExitStack, contextmanager
import json
import os
from pathlib import Path
import re
import subprocess as sp
import sys
import time
import uuid

from capture import logged, read, sha, write

RED = "8c7e8dfdd4ee90d5ba584b5f3594df9586da8cc3 1ac124d9f83a8bea8e67919e60b0d7300ad20ab2"
GREEN = "1e9bed617c8bfdd801c4186fda60753ceb38077a 5ccbffcbfb5c3775b9a6568035f03ad48d377ecb"
CASES = {
    "button_metrics": "button_metrics_match_independent_controls_before_mount",
    "date_picker": "empty_day_is_unselected_until_chosen",
}
SIM = ("xcrun", "simctl")
MODEL = Path("apple/tool/simulator-pin.json")


@contextmanager
def checkout(label, runtime, out, tree):
    out.mkdir()
    logged(out / "tree.log", "git", "worktree", "add", "--detach", tree, label.split()[0], timeout=900)
    git = ("git", "-C", tree)
    assert read(*git, "log", "-1", "--format=%H %T") == label
    assert not read(*git, "status", "--porcelain")
    logged(out / "install.log", "bun", "install", "--frozen-lockfile", cwd=tree, timeout=180)
    assert not read(*git, "status", "--porcelain")
    model = tree / MODEL
    before = model.read_bytes()
    phone = json.loads(before)
    stock = "com.apple.CoreSimulator.SimRuntime.iOS-26-5"
    assert phone["runtime"] == stock
    try:
        rid = stock.replace("26-5", runtime.replace(".", "-"))
        if rid != stock:
            # The extra 27.2 trial changes only the test phone's OS.
            phone["runtime"] = rid
            model.write_bytes(before.replace(stock.encode(), rid.encode()))
            assert json.loads(model.read_bytes()) == phone
        changes = read(*git, "diff")
        write(out / "revision.json", dict(pin=label, phone=phone, diff=changes))
        yield phone
        assert changes == read(*git, "diff")
    finally:
        model.write_bytes(before)
    assert not read(*git, "status", "--porcelain")


def judge(name, red, rc, text):
    def has(line):
        return line in {s.strip() for s in text.splitlines()}

    ok = rc == 0 and "test result: ok. 1 passed; 0 failed;" in text
    if name == "date_picker":
        return ok and has("Unexpected selected day") and has("Calendar checks passed")
    matches = set(re.findall(r"^scale=([\d.]+) maxErrorPixels=([\d.e+-]+) failures=(\d+)\s*$", text, re.M))
    if len(matches) != 1:
        return False
    scale, error, failures = map(float, matches.pop())
    passed = has("BUTTON_METRICS_PASSED 7938")
    if red:
        witness = "UICTContentSizeCategoryAccessibilityXL " in text and " vs " in text
        return (rc == 101 and "test result: FAILED. 0 passed; 1 failed;" in text and witness
                and not passed and scale > 0 and error > 1.000001 and failures > 0)
    return ok and passed and scale > 0 and 0 <= error <= 1.000001 and failures == 0


def compile_tests(tree, folder):
    build = tree / "target"
    assert not build.exists()
    path = folder / "compile.log"
    tests = [arg for name in CASES for arg in ("--test", name)]
    logged(path, "cargo", "test", "--locked", "--target-dir", build, "-p", "exact-apple-tool",
           *tests, "--no-run", "--message-format=json", cwd=tree, timeout=2400)
    cargo = [json.loads(line) for line in path.read_text().splitlines() if line.startswith("{")]
    units = [m for m in cargo if m.get("reason") == "compiler-artifact"]
    assert units and not any(unit["fresh"] for unit in units)
    programs = {}
    for name, case in CASES.items():
        binary, = [Path(m["executable"]).resolve(strict=True) for m in units
                   if m["target"]["name"] == name and m["executable"]]
        assert build in binary.parents and case + ": test" in read(binary, "--list")
        programs[name] = binary, sha(binary)
    write(folder / "prepared.json", dict(end=time.time(), units=len(units),
          programs={k: digest for k, (_, digest) in programs.items()}))
    return programs


def check_arm(label, sim, tree, folder, programs):
    result = {}
    for name, case in CASES.items():
        binary, digest = programs[name]
        assert sha(binary) == digest
        args = [binary, "--exact", "--test-threads=1", "--ignored", case, "--show-output"]
        start = time.time()
        path = folder / (name + ".txt")
        env = dict(os.environ, EXACT_TEST_BOOTED_SIMULATOR=sim, CARGO_TARGET_DIR=str(tree / "target"))
        with path.open("xb") as log:
            rc = sp.run(args, env=env, cwd=tree, stdout=log, stderr=sp.STDOUT, timeout=720).returncode
        assert sha(binary) == digest
        passed = judge(name, label == RED, rc, path.read_text())
        result[name] = passed
        write(path.with_suffix(".json"), dict(binary=digest, case=case, exit=rc,
              as_expected=passed, started=start, finished=time.time()))
    return result


def main():
    runtime, temp = sys.argv[1:]
    assert runtime in ("26.5", "27.2")
    out = Path(temp).resolve() / "calendar-results"
    out.mkdir()
    xcode = read("xcodebuild", "-version")
    assert xcode.splitlines()[0] == f"Xcode {runtime}"
    base = json.loads(read("git", "show", f"{RED.split()[0]}:{MODEL}"))
    base["runtime"] = base["runtime"].replace("26-5", runtime.replace(".", "-"))
    oslist = json.loads(read(*SIM, "list", "runtimes", "-j"))["runtimes"]
    target, = [os for os in oslist if os["identifier"] == base["runtime"] and os["isAvailable"]]
    write(out / "host.json", dict(xcode=xcode, runtime=target, machine=read("uname", "-m"), mac=read("sw_vers")))
    with ExitStack() as cleanup:
        ready = {}
        for name, rev in [("red", RED), ("green", GREEN)]:
            tree = out.with_name(name + "-source")
            assert not tree.exists() and not tree.is_symlink()
            phone = cleanup.enter_context(checkout(rev, runtime, out / name, tree))
            assert phone == base
            ready[name] = rev, tree, compile_tests(tree, out / name)
        udid = read(*SIM, "create", "Native control checks " + uuid.uuid4().hex, base["device_type"], base["runtime"])
        uuid.UUID(udid)
        try:
            logged(out / "boot.log", *SIM, "bootstatus", udid, "-b", timeout=600)
            results = {}
            for name, (revision, tree, programs) in ready.items():
                try:
                    results[name] = check_arm(revision, udid, tree, out / name, programs)
                except (AssertionError, sp.SubprocessError, ValueError) as error:
                    write(out / (name + ".fault.json"), dict(fault=repr(error)))
                    results[name] = {}
            write(out / "comparison.json", results)
            assert all(sorted(arm) == sorted(CASES) and all(arm.values()) for arm in results.values()), results
        finally:
            logged(out / "delete.log", *SIM, "delete", udid, timeout=240)


if __name__ == "__main__":
    main()
