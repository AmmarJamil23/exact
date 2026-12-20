"""Locate the failure in the full Fieldbook test and check the divider separately."""
import json
import os
import shutil
import signal
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory

from appkit import RESULTS, archive, checkout, git, record, run, test
from divider_fixture import inputs
from fieldbook import HEAD, BASE, check

BINARY = Path("Fieldbook.app/Contents/MacOS/Fieldbook")
FULL = {"light", "panel", "note", "saved", "markdown", "table", "narrow", "dark"}


def frames(report, pid, executable):
    if report.get("pid") != pid or report.get("procPath") != str(executable):
        return
    thread = report["threads"][report["faultingThread"]]
    for frame in thread["frames"]:
        image = report["usedImages"][frame["imageIndex"]]
        if image.get("path") == str(executable):
            base = image["base"]
            yield base, base + frame["imageOffset"]


def crash_locations(pid, executable, symbols):
    directory = Path.home() / "Library/Logs/DiagnosticReports"
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        for path in sorted(directory.rglob("Fieldbook*.ips"), reverse=True):
            try:
                _, _, body = path.read_text().partition("\n")
                addresses = list(frames(json.loads(body), pid, executable))[:8]
            except (OSError, ValueError, IndexError, KeyError):
                continue
            if addresses:
                result = subprocess.check_output([
                    "xcrun", "atos", "-o", symbols, "-arch", "arm64",
                    "-l", hex(addresses[0][0]), "-fullPath", "-inline",
                    *(hex(pc) for _, pc in addresses),
                ], text=True, timeout=15)
                return result
        time.sleep(0.25)
    return "No crash report for the test executable.\n"


def evaluate(returncode, stderr, folder, images, *, worker, fixed):
    if "exact-macos refusal:" in stderr:
        raise RuntimeError("The app refused the plan")
    expected = 0 if fixed else -signal.SIGTRAP
    if returncode != expected:
        raise RuntimeError(f"Expected exit {expected}, got {returncode}")
    check(folder, worker=worker, fixed=fixed)
    if fixed:
        required = {"markdown"} if folder.name == "focused" else FULL
        if not required <= images:
            raise ValueError(f"Missing images {required - images}")


def replay(fixture, folder, *, worker, fixed):
    folder.mkdir()
    with TemporaryDirectory(dir=fixture.parent) as tmp:
        home = Path(tmp).resolve()
        app = home / BINARY.parts[0]
        run("ditto", fixture / app.name, app)
        run("plutil", "-replace", "CFBundleIdentifier", "-string",
            "test.Fieldbook." + home.name, app / "Contents/Info.plist")
        env = dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home),
                   TMPDIR=str(home), EXERCISE=folder.name, CAPTURES=str(folder))
        out, err = folder / "stdout.txt", folder / "stderr.txt"
        with out.open("wb") as stdout, err.open("wb") as stderr:
            with subprocess.Popen([home / BINARY, "--exact-background"], cwd=home,
                                  env=env, stdout=stdout, stderr=stderr) as process:
                try:
                    process.wait(timeout=180)
                except subprocess.TimeoutExpired:
                    process.kill()
                    raise
        code = process.returncode
        print(folder.relative_to(RESULTS), "exit", code, err.read_text()[:1000], flush=True)
        (folder / "exit.txt").write_text(str(code))
        if code < 0:
            debug = next(fixture.glob("**/DWARF/Fieldbook"), fixture / BINARY)
            report = crash_locations(process.pid, home / BINARY, debug)
            (folder / "crash-locations.txt").write_text(report)
            print(report[:1800], flush=True)
        images = set()
        for name in FULL:
            image = home / f"{name}.png"
            if image.is_file():
                shutil.copy(image, folder)
                with image.open("rb") as png:
                    if png.read(8) == b"\x89PNG\r\n\x1a\n":
                        images.add(name)
        evaluate(code, err.read_text(), folder, images, worker=worker, fixed=fixed)


def main():
    errors = []
    for revision, label in [(HEAD, "fix"), (BASE, "base")]:
        checkout(revision)
        fixtures = inputs()

        def verify():
            changed = set(git("diff", "--name-only", "HEAD").splitlines())
            if (git("rev-parse", "HEAD") != revision or changed != {str(p) for p in fixtures}
                    or any(path.read_text() != s for path, s in fixtures.items())):
                raise ValueError("Product or test inputs changed")

        try:
            for path, source in fixtures.items():
                path.write_text(source)
            for engine in ["worker", "main"]:
                worker = engine == "worker"
                folder = RESULTS / label / engine
                record(folder)
                marker = RESULTS.parent / f"fixture-path-{label}-{engine}"
                verify()
                test("build_fieldbook_replay", ENGINE=engine, FIXTURE_PATH=str(marker))
                fixture = Path(marker.read_text()).resolve()
                name = "macos-fieldbook-window" if worker else "macos-fieldbook-direct"
                if fixture.parent != (Path.cwd() / "target" / name).resolve():
                    raise ValueError("Wrong fixture")
                if worker:
                    archive(fixture.parent / BINARY.parts[0], folder)
                for exercise in ["full", "focused"]:
                    try:
                        replay(fixture, folder / exercise, worker=worker, fixed=revision == HEAD)
                    except (ValueError, RuntimeError, FileNotFoundError,
                            subprocess.SubprocessError) as failure:
                        note = f"{label}, {engine}, {exercise}: {failure}"
                        print(note, flush=True)
                        errors.append(note)
                verify()
        finally:
            run("git", "restore", "--", *fixtures)
    if errors:
        raise RuntimeError("\n".join(errors))


if __name__ == "__main__":
    main()
