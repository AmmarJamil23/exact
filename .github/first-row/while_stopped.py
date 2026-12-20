from pathlib import Path
import re
import subprocess
import sys


def check(body):
    lines = body.strip().splitlines()
    pc = int(lines[0].split()[0], 16)
    expected = {"_mach_absolute_time", "_thread_suspend", "_thread_get_state", "_thread_resume"}
    calls = []
    for i, line in enumerate(lines):
        code, _, note = line.partition(";")
        at, op, *args = code.replace(",", " ").split()
        if int(at, 16) != pc + i * 4:
            raise ValueError("discontinuous function")
        if op == "bl":
            prefix, name = note.strip().rsplit(":", 1)
            if prefix != "symbol stub for" or name.strip() not in expected:
                raise ValueError("unexpected call")
            calls.append(name.strip())
        elif op == "b" or op.startswith(("b.", "cb", "tb")):
            if (int(args[-1], 16) - pc) not in range(0, 4 * len(lines), 4):
                raise ValueError("external jump")
        elif op in ("brk", "bfi", "bfxil", "bic"):
            continue
        elif op.startswith(("b", "stxr", "ldxr", "svc", "eret", "dc")) or op.startswith("."):
            raise ValueError("unexpected instruction")
    if set(calls) != expected:
        raise ValueError("missing call")
    if calls.count("_thread_suspend") != 1 or calls.count("_thread_resume") != 1:
        raise ValueError("more than one stop")


def test():
    calls = ("mach_absolute_time", "thread_suspend", "thread_get_state", "thread_resume")
    inside = "".join(f"{4*i:016x} bl 0xabcd ; symbol stub for: _{fn}\n" for i, fn in enumerate(calls))
    for tail in ("b.eq 0x4", "cbnz x8, 0xc", "brk #0", "ret"):
        check(inside + "10 " + tail)
    for tail in ("br x2", "b.eq 0x3", "tbnz w3, #3, 0x20", "bl 0x4", "blr x8",
                 "bl 0x0 ; symbol stub for: _printf", "bl 0xa ; symbol stub for: _thread_resume"):
        try:
            check(inside + "10 " + tail)
        except ValueError:
            continue
        raise AssertionError(tail)


if __name__ == "__main__":
    test()
    if len(sys.argv) != 1:
        listing = subprocess.check_output(["xcrun", "otool", "-tvV", sys.argv[1]], text=True)
        body, = re.findall(r"(?m)^_snapshot:\n((?:^[0-9a-f]{16}\s[^\n]+\n)+)", listing)
        with Path(sys.argv[2]).open("x") as f:
            f.write(body)
        check(body)
