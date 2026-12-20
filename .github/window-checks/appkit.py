"""Run one named AppKit test and keep the app it built."""
import os
import subprocess
from pathlib import Path

RESULTS = Path(os.environ["RUNNER_TEMP"]) / "results"


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def checkout(revision):
    run("git", "diff", "--exit-code", "HEAD")
    run("git", "fetch", "--quiet", "origin", revision)
    run("git", "checkout", "--quiet", "--detach", "FETCH_HEAD")
    if git("rev-parse", "HEAD") != revision:
        raise ValueError("Wrong checkout")
    run("git", "log", "-1", "--format=%H %T %s")
    run("bun", "install", "--frozen-lockfile")
    run("cargo", "+1.100.1", "fetch", "--locked")


def test(name, *, expect_failure=False, **env):
    args = ["cargo", "+1.100.1", "test", "--locked", "-p", "exact-macos",
            "--test", "appkit_hardware", "--", "--ignored", "--exact", name,
            "--show-output", "--color", "never"]
    result = subprocess.run(args, env=dict(os.environ, **env), text=True, stdout=subprocess.PIPE)
    print(result.stdout, end="", flush=True)
    if expect_failure:
        code, verdict, tally = 101, "FAILED", "0 passed; 1 failed"
    else:
        code, verdict, tally = 0, "ok", "1 passed; 0 failed"
    lines = result.stdout.splitlines()
    named = f"test {name} ... {verdict}"
    summary = f"test result: {verdict}. {tally}; 0 ignored;"
    if result.returncode != code or named not in lines or not any(s.startswith(summary) for s in lines):
        raise RuntimeError(f"{name}: expected {tally}, cargo exited {result.returncode}")


def archive(app, folder):
    run("codesign", "--verify", "--strict", app)
    run("ditto", "-c", "-k", "--keepParent", app, folder / f"{app.stem}.zip")


def record(folder):
    folder.mkdir(parents=True)
    (folder / "revision.txt").write_text(git("log", "-1", "--format=%H %T %s") + "\n")
    with (folder / "test.diff").open("w") as output:
        run("git", "diff", "HEAD", stdout=output)
