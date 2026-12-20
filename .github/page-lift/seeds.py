"""Run each product's own menu test, including its seeded refusals."""
import json
import re
import subprocess as sp
from pathlib import Path

from build import PINS
from check import RESULTS, checkout, git, verify, write

DEVICE = Path("apple/tool/simulator-pin.json")
TEST = ["cargo", "test", "--locked", "-p", "exact-apple-tool", "--test",
        "native_bar_identifiers", "link_menu_tracks_the_opening_and_live_submenu",
        "--", "--ignored", "--exact", "--show-output"]
EXPECTED = {"base":22, "wmo":24, "menu-only":25, "split":24, "owned":24}


def run(arm):
    commit, tree = PINS[arm]
    checkout(commit)
    verify(commit, tree)
    out = RESULTS / "seeds" / arm
    out.mkdir(parents=True)
    before = DEVICE.read_bytes()
    old = b"com.apple.CoreSimulator.SimRuntime.iOS-26-5"
    assert before.count(old) == 1
    try:
        DEVICE.write_bytes(before.replace(old, old.replace(b"26-5", b"27-2")))
        assert git("diff","--numstat") == "1\t1\t" + str(DEVICE)
        write(out/"test.json", dict(commit=commit, tree=tree, command=TEST, override=git("diff")))
        with (out/"seeded.log").open("xb") as f:
            proc = sp.run(TEST, timeout=2400, stdout=f, stderr=sp.STDOUT)
    finally:
        DEVICE.write_bytes(before)
        verify(commit, tree)
    log = (out/"seeded.log").read_text()
    rows = re.findall(r"^link_menu refused: (.+) \((\d+)\)$", log, re.M)
    passed = proc.returncode == 0 and "test result: ok. 1 passed; 0 failed" in log
    complete = [int(n) for _,n in rows] == list(range(EXPECTED[arm]))
    write(out/"outcome.json", dict(exit=proc.returncode, passed=passed, complete=complete, caught=[m for m,_ in rows]))
    return passed and complete


if __name__ == "__main__":
    import traceback
    failed=[]
    for arm in PINS:
        print(arm, flush=True)
        try:
            if run(arm):
                continue
        except Exception:
            traceback.print_exc()
        failed.append(arm)
    if failed:
        raise SystemExit(", ".join(failed))
