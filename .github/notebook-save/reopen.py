"""Run the repo's account XCTest against signed local or account Notes apps."""
from contextlib import ExitStack, contextmanager, nullcontext
from pathlib import Path
import errno, json, os, plistlib, re, selectors, shutil, socket
import subprocess as sp
import sys, traceback, uuid
from cold import SIM, PHONE, devices, fresh_phone, tree
from process import live_app
from screens import photos, record
from receipts import logged, read, sha, write
from stories import titles, priorities

HERE = Path(__file__).resolve().parent
TEMP = Path(os.environ["RUNNER_TEMP"])
OUT = TEMP / "saved"
COMMAND = ["xcodebuild", "-project", HERE / "Observe.xcodeproj", "-scheme", "Observe",
           "-derivedDataPath", HERE / "tests", "-jobs", "1", "-parallel-testing-enabled", "NO",
           "ARCHS=arm64", "CODE_SIGNING_ALLOWED=NO"]


def offline():
    with socket.socket() as connection:
        connection.settimeout(1)
        assert connection.connect_ex(("127.0.0.1", 8787)) == errno.ECONNREFUSED


@contextmanager
def provider(account, path):
    offline()
    program = HERE / "pick_note_account"
    with sp.Popen([program, account], stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE) as proc:
        try:
            with selectors.DefaultSelector() as ready:
                ready.register(proc.stdout, selectors.EVENT_READ)
                assert ready.select(timeout=60) and proc.stdout.readline() == b"listening\n"
            yield
            assert proc.poll() is None, "the provider left mid-test"
            counts, _ = proc.communicate(b"quit\n", timeout=60)
            assert proc.returncode == 0
            count = int(counts.strip())
            write(path, dict(account=account, requests=count, server=sha(program)))
            assert count > 0
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.communicate(timeout=30)
    offline()


def packages(folder, want, suite):
    loaded = {}
    for key, cell in want["cases"].items():
        pack = folder / str(cell["artifact"]) / cell["pack"]
        assert json.loads((pack/"revision.json").read_bytes()) == cell["source"]
        assert json.loads((pack/"failures.json").read_bytes()) == {}
        base = pack / f'{suite}-{cell["cell"]}-release'
        for name, digest in cell["hash"].items():
            assert sha(base / name) == digest, (key, name)
        dest = HERE / "apps" / key
        dest.mkdir(parents=True)
        read("unzip", "-q", base / cell["archive"], "-d", dest)
        app, = dest.iterdir()
        assert app.suffix == ".app" and tree(app) == cell["bundle"]
        read("codesign", "--verify", "--strict", app)
        info = plistlib.loads((app / "Info.plist").read_bytes())
        assert info["CFBundleIdentifier"] == want["id"] and info["CFBundleExecutable"] == cell["program"]
        loaded[key] = app
    return loaded


def observations(lines):
    steps, shots, wanted = [], [], None
    for line in lines:
        if found := re.search(r"(?:^|\s)NOTES AX (.*)$", line):
            assert wanted is None
            wanted = json.loads(found.group(1))
            shots.append(wanted)
        if found := re.search(r"(?:^|\s)ACCOUNT STEP (\d+\.\d+)s (.*)$", line):
            when, action = found.groups()
            if action.startswith("book "):
                assert wanted is not None and wanted == json.loads(action[5:])
                wanted = None
            else:
                assert wanted is None
            steps.append((float(when), action))
    return steps, shots, wanted


def verify(steps, pending, visit):
    assert steps and [action for _, action in steps] == visit.steps and pending is None, visit.name
    elapsed = [second for second, _ in steps]
    assert elapsed == sorted(elapsed), elapsed


def verify_phone(rows, unit, build):
    os_row, = rows
    assert uuid.UUID(os_row["phone"]) == uuid.UUID(unit)
    assert os_row["version"] == "27.2.0" and os_row["system"].endswith(f"(Build {build})")


def drive(unit, want, apps, visit, last, dest):
    print(dest.name, visit.name, visit.build, flush=True)
    cell = want["cases"][visit.build]
    d = dest / visit.name
    d.mkdir()
    app = apps[visit.build]
    if visit.build != last:
        logged(d / "install.log", *SIM, "install", unit, app, timeout=180)
    actual = Path(read(*SIM, "get_app_container", unit, want["id"], "app")).resolve()
    inventory = tree(actual)
    write(d / "unit.json", dict(source=cell["source"], bundle=inventory, device=unit,
                                container=read(*SIM, "get_app_container", unit, want["id"], "data"),
                                path=str(actual), scenario=visit._asdict()))
    assert inventory == cell["bundle"]
    prefix = HERE / "scratch" / dest.name / visit.name
    prefix.mkdir(parents=True)
    raw = prefix / "test.log"
    result = prefix / "observe.xcresult"
    os.environ.update(TEST_RUNNER_ACCOUNT_APP=want["id"], TEST_RUNNER_ACCOUNT_SCRIPT=";".join(visit.steps))
    can_film = os.environ.get("FILM_LOCAL_WALK") == "1" and cell["program"] == "Notebook"  # Never film a sign-in sheet.
    movie = record(unit, prefix, d) if can_film and visit.film else nullcontext()
    try:
        with movie, live_app(unit, want["id"], actual / cell["program"], d, abrupt=visit.abrupt):
            logged(raw, *COMMAND, "-destination", f"id={unit}", "-resultBundlePath", result,
                   "test-without-building", "-only-testing:Observe/Observe/testScript", timeout=1200)
    finally:
        if raw.is_file():
            shutil.copyfile(raw.with_suffix(".step.json"), d / "run.json")
            log = raw.read_text(errors="replace")
            phones = [json.loads(s) for s in re.findall(r"NOTES PHONE (.+)$", log, re.M)]
            write(d/"on-phone.json", phones)
            matches = re.findall(r"(?:^|\s)NOTES DONE (\d+) (\d+) (\d+)\r?$", log, re.M)
            if matches:
                (all_buttons, keyboard, editor), = matches
                write(d/"done.json", dict(buttons=int(all_buttons), keyboard=int(keyboard), editor=int(editor)))
            steps, shots, pending = observations(log.splitlines())
            write(d / "seen.json", dict(steps=steps, snapshots=shots, pending=pending))
            passed = [s for _, s in steps]
            assert visit.steps[:len(passed)] == passed
            partial = visit._replace(steps=passed)
            if result.is_dir() and any(s.startswith("book ") for s in passed):
                failing = sys.exc_info()[0] is not None
                try:
                    photos(unit, result, partial, d)
                except Exception as err:
                    write(d/"missing-images.json", dict(kind=type(err).__name__))
                    if not failing:
                        raise
    verify_phone(phones, unit, json.loads((OUT/"runtime.json").read_bytes())["build"])
    verify(steps, pending, visit)
    assert (d/"screens.json").is_file()
    return visit.build


def journey(unit, want, apps, visits, dest):
    user = last = None
    with ExitStack() as server:
        for visit in visits:
            if user != visit.login:
                server.close()
                user = visit.login
                if user:
                    server.enter_context(provider(user, dest / f"{visit.name}.server.json"))
            if not user:
                offline()
            last = drive(unit, want, apps, visit, last, dest)
            if not user:
                offline()


def main(suite, part="all"):
    assert suite in ("account", "local")
    OUT.mkdir()
    want = json.loads((HERE / "packs.json").read_bytes())["suites"][suite]
    write(OUT / "inputs.json", want)
    apps = packages(TEMP / "packs", want, suite)
    logged(OUT / "compile.log", *COMMAND, "-destination", "generic/platform=iOS Simulator",
           "build-for-testing", timeout=300)
    candidates = json.loads(read(*SIM, "list", "runtimes", "-j"))["runtimes"]
    runtime = "com.apple.CoreSimulator.SimRuntime.iOS-27-2"
    ready = [r for r in candidates if r["version"] == "27.2" and r["identifier"] == runtime
             and r["isAvailable"] and "arm64" in r["supportedArchitectures"]
             and any(p["identifier"] == PHONE for p in r["supportedDeviceTypes"])]
    build, = {r["buildversion"] for r in ready}
    write(OUT / "runtime.json", dict(runtime=runtime, phone=PHONE, build=build, simulators=ready,
                                    developer=read("xcodebuild", "-version"),
                                    recipe=os.environ["GITHUB_SHA"], observe=sha(HERE / "Observe.swift")))
    used = {uuid.UUID(d["udid"]) for group in devices().values() for d in group}
    runs = {"titles": titles(suite == "account")}
    if suite == "local":
        runs["priorities"] = priorities()
    if part != "all":
        runs = {part: runs[part]}
    errors = {}
    with fresh_phone(OUT/"template", runtime, used) as template:
        logged(OUT/"shutdown.log", *SIM, "shutdown", template, timeout=300)
        for name, story in runs.items():
            dest = OUT / name
            try:
                with fresh_phone(dest, runtime, used, template) as unit:
                    journey(unit, want, apps, story, dest)
            except Exception as error:
                frames = [(Path(f.filename).name, f.lineno, f.name) for f in traceback.extract_tb(error.__traceback__)]
                errors[name] = dict(kind=type(error).__name__, frames=frames)
    write(OUT / "failures.json", errors)
    if errors:
        sys.exit(", ".join(errors))


if __name__ == "__main__":
    main(*sys.argv[1:])
