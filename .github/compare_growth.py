"""Alternate both revisions on the same machine. Keep the original test and limit."""
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

PINS = {
    "base": "f8b34d331391cdf79a6ad165a4dc91312e428723",
    "fix": "38f972f97ab1249a3fbf2064ce2e550bb1d88a94",
}
MODES = ["original", "show-times"]
SOURCE = Path("contract/cli/tests/growth.rs")
TEST = "four_times_the_uses_compile_in_about_four_times_as_long"


def run(*cmd):
    return subprocess.check_output(cmd, text=True)


def checkout(label):
    if run("git", "status", "--porcelain"):
        raise ValueError("Checkout has local changes")
    pin = PINS[label]
    run("git", "checkout", "--quiet", "--detach", pin)
    if run("git", "rev-parse", "HEAD").strip() != pin:
        raise ValueError("Wrong revision")


def with_report(test):
    declaration = f"fn {TEST}() {{\n".encode()
    head, tail = test.split(declaration)
    body, rest = tail.split(b"\n}", 1)
    end = b"    let ratio = large.as_secs_f64() / small.as_secs_f64();\n"
    if body.count(end) != 1:
        raise ValueError("The measurement changed")
    report = b'    println!("times_ns {} {}", small.as_nanos(), large.as_nanos());\n'
    measured = body.replace(end, end + report)
    return head + declaration + measured + b"\n}" + rest


def build_pair(directory, label):
    checkout(label)
    print(run("git", "log", "-1", "--format=%H %T %s"))
    print(run("bun", "install", "--frozen-lockfile"))
    original = SOURCE.read_bytes()
    builds = {}
    try:
        for mode in MODES:
            if mode == "show-times":
                SOURCE.write_bytes(with_report(original))
            log = run("cargo", "test", "--locked", "-p", "contract", "--test", "growth",
                      "--no-run", "--message-format=json-render-diagnostics")
            rows = map(json.loads, log.splitlines())
            path, = [r["executable"] for r in rows if r["reason"] == "compiler-artifact"
                     and r["target"]["name"] == "growth" and r["executable"]]
            dest = directory / f"{label}-{mode}"
            shutil.copy2(path, dest)
            with dest.open("rb") as executable:
                digest = hashlib.file_digest(executable, "sha256").hexdigest()
            print(dest.name, digest, flush=True)
            builds[mode] = dest
    finally:
        SOURCE.write_bytes(original)
    if builds["original"].read_bytes() == builds["show-times"].read_bytes():
        raise ValueError("Both builds used the same test")
    checkout(label)
    return original, builds


def sample(program, mode):
    p = subprocess.run([program, TEST, "--exact", "--show-output", "--color", "never"],
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    passed = p.returncode == 0
    print(program.name, p.stdout, flush=True)
    marker = "ok" if passed else "FAILED"
    if f"test {TEST} ... {marker}" not in p.stdout.splitlines():
        raise ValueError("Missing test")
    times = re.findall(r"^times_ns (\d+) (\d+)$", p.stdout, re.M)
    if mode == "show-times":
        (pair,) = times
        small, large = map(int, pair)
        if min(small, large) <= 0 or (large / small <= 4.6) != passed:
            raise ValueError("Times disagree with the test")
        print(f"CPU ratio {large / small:.3f}", flush=True)
    elif times:
        raise ValueError("Expected the original test")
    return passed


def main():
    directory = Path(os.environ["RUNNER_TEMP"]) / "binaries"
    directory.mkdir()
    os.environ["EXACT_ROOT"] = str(Path.cwd())
    built = {label: build_pair(directory, label) for label in PINS}
    if built["fix"][0] != built["base"][0]:
        raise ValueError("The test input differs")
    failures = []
    for label, mode in itertools.product(["base", "fix", "fix", "base"], MODES):
        checkout(label)
        program = built[label][1][mode]
        if not sample(program, mode):
            failures.append(program.name)
    if failures:
        raise RuntimeError(f"Failed tests {failures}")


if __name__ == "__main__":
    main()
