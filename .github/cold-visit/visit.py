"""Film #4213 on the reported phone and OS. This test never edits an Exact app."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib, json, os, plistlib, shutil, signal, subprocess as sp, time, uuid
from pathlib import Path
from threading import Event
from receipts import live, logged, read, sha, write

SIM = ("xcrun", "simctl")
HERE = Path(__file__).resolve().parent
PHONE = "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"
ID = "org.example.glassvisit"
VISITS = ["reported-base", "reported-fix", "main-base", "two-fix", "two-base"]


def tree(bundle):
    files = {}
    for p in bundle.rglob("*"):
        assert not p.is_symlink(), p
        if p.is_file():
            files[p.relative_to(bundle).as_posix()] = sha(p)
    return hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()


def unpack(name, pins, folder, dest):
    series, cell = name.split("-")
    source = folder / series
    pin = pins[series]
    version = pin["cells"][cell]
    assert (source / "recipe").read_text().split()[0] == pin["recipe"]
    assert (source / cell / "input").read_text().split()[:2] == [version["commit"], version["tree"]]
    archive = source / cell / version["file"]
    assert sha(archive) == version["package"]
    dest.mkdir()
    if archive.suffix == ".zip":
        read("unzip", "-q", archive, "-d", dest)
    else:
        read("tar", "-xzf", archive, "-C", dest)
    app, = dest.iterdir()
    assert app.name == "FirstSave.app" and tree(app) == version["bundle"]
    read("codesign", "--verify", "--strict", app)
    return app


def find_phone(runtimes):
    hits = [r for r in runtimes if (r["version"], r["buildversion"]) == ("26.3.1", "23D8133")
            and r["isAvailable"] and r["identifier"].startswith("com.apple.CoreSimulator.SimRuntime.iOS-")
            and "arm64" in r["supportedArchitectures"]
            and any(p["identifier"] == PHONE for p in r["supportedDeviceTypes"])]
    assert len(hits) <= 1
    return hits[0]["identifier"] if hits else None


def runtime(out):
    def check(attempt):
        all_os = json.loads(read(*SIM, "list", "runtimes", "-j"))["runtimes"]
        write(out / f"installed-{attempt}.json", all_os)
        return find_phone(all_os)
    found = check("before")
    if found is None:
        logged(out / "download.log", "xcodebuild", "-downloadPlatform", "iOS",
               "-buildVersion", "26.3.1", "-architectureVariant", "arm64", timeout=2100)
        found = check("after")
    assert found, "Missing the runtime from #4213"
    return found


def turn_app():
    app = HERE / "Turn.app"
    app.mkdir()
    scene = dict(UISceneConfigurations=dict(UIWindowSceneSessionRoleApplication=[
        dict(UISceneConfigurationName="Default", UISceneDelegateClassName="Turn.Scene")]))
    info = dict(CFBundleExecutable="Turn", CFBundleIdentifier="org.example.measureturn",
                CFBundleName="Turn", CFBundlePackageType="APPL", CFBundleVersion="1", MinimumOSVersion="18.0",
                CFBundleSupportedPlatforms=["iPhoneSimulator"], UIDeviceFamily=[1], LSRequiresIPhoneOS=True,
                UILaunchScreen={}, UIApplicationSceneManifest=scene,
                UISupportedInterfaceOrientations=["UIInterfaceOrientation"+s
                    for s in ("Portrait", "LandscapeLeft", "LandscapeRight")])
    (app / "Info.plist").write_bytes(plistlib.dumps(info))
    read("xcrun", "--sdk", "iphonesimulator", "swiftc", "-parse-as-library", "-module-name", "Turn",
         "-target", "arm64-apple-ios18.0-simulator", HERE / "Turn.swift", "-o", app / "Turn")
    read("codesign", "--force", "--sign", "-", app)
    return app


def changes(program, stop, dest):
    previous = None
    with dest.open("x") as file:
        while True:
            result = sp.run(["pgrep", "-x", "FirstSave"], stdout=sp.PIPE, timeout=5)
            assert result.returncode in (0, 1)
            pids = [int(s) for s in result.stdout.split() if live(int(s), program)]
            if pids != previous:
                print(json.dumps(dict(time=time.time(), pids=pids)), file=file, flush=True)
                previous = pids
            if stop.wait(0.5):
                return


@contextmanager
def record(udid, program, out):
    stop = Event()
    movie = out / "visit.mp4"
    command = [*SIM, "io", udid, "recordVideo", "--codec", "h264", str(movie)]
    with (out / "record.log").open("xb") as log, ThreadPoolExecutor(1) as pool:
        watcher = pool.submit(changes, program, stop, out / "processes.jsonl")
        try:
            started = time.time()
            p = sp.Popen(command, stdout=log, stderr=sp.STDOUT)
            try:
                try:
                    p.wait(timeout=2)
                    raise RuntimeError("Recorder stopped before launch")
                except sp.TimeoutExpired:
                    if watcher.done():
                        watcher.result()
                yield
            finally:
                if p.poll() is None:
                    p.send_signal(signal.SIGINT)
                    try:
                        p.wait(timeout=30)
                    except sp.TimeoutExpired:
                        p.kill()
                        p.wait()
                write(out / "movie.json", dict(command=command, start=started, end=time.time(),
                      exit=p.returncode, video=sha(movie) if movie.is_file() else None))
        finally:
            stop.set()
            watcher.result()
    assert movie.stat().st_size > 0


def film(app, gauge, runtime, common, out):
    out.mkdir()
    udid = read(*SIM, "create", out.name, PHONE, runtime)
    assert uuid.UUID(udid)
    try:
        logged(out / "boot.log", *SIM, "bootstatus", udid, "-b", timeout=300)
        read("open", "-g", "-a", Path(os.environ["DEVELOPER_DIR"]) / "Applications/Simulator.app",
             "--args", "-CurrentDeviceUDID", udid)
        info, = [d for d in json.loads(read(*SIM, "list", "devices", "-j"))["devices"][runtime]
                 if d["udid"] == udid]
        assert info["state"] == "Booted" and info["deviceTypeIdentifier"] == PHONE
        for bundle in (gauge, app):
            logged(out / f"install-{bundle.stem}.log", *SIM, "install", udid, bundle, timeout=180)
        installed = Path(read(*SIM, "get_app_container", udid, ID, "app")).resolve()
        expected, actual = tree(app), tree(installed)
        write(out / "device.json", dict(device=info, installed=str(installed), expected=expected, got=actual))
        assert expected == actual
        result = HERE / (out.name + ".xcresult")
        try:
            with record(udid, installed / "FirstSave", out):
                logged(out / "tests.log", *common, "-destination", f"id={udid}", "-resultBundlePath",
                       result, "test-without-building", timeout=480)
        finally:
            if result.exists():
                read("ditto", "-c", "-k", "--keepParent", result, out / "result.zip")
                logged(out / "export.log", "xcrun", "xcresulttool", "export", "attachments",
                       "--path", result, "--output-path", out / "pictures", timeout=120)
    finally:
        logged(out / "delete.log", *SIM, "delete", udid, timeout=180)


def main():
    out = HERE.parent / "cold-results"
    out.mkdir()
    pins = json.loads((HERE / "pins.json").read_text())
    write(out / "plan.json", dict(pins=pins, recipe=read("git", "log", "-1", "--format=%H %T"),
          sources={p.name: sha(p) for p in HERE.iterdir() if p.suffix in {".py", ".swift"}},
          mac=read("sw_vers"), arch=read("uname", "-m"), xcode=read("xcodebuild", "-version"),
          free=shutil.disk_usage(HERE).free, order=VISITS))
    apps = {name: unpack(name, pins, HERE / "products", HERE / name) for name in VISITS}
    gauge = turn_app()
    common = ["xcodebuild", "-project", HERE / "Observe.xcodeproj", "-scheme", "Observe",
              "-derivedDataPath", HERE / "tests", "-jobs", "1", "-parallel-testing-enabled", "NO",
              "ARCHS=arm64", "CODE_SIGNING_ALLOWED=NO"]
    logged(out / "compile.log", *common, "-destination", "generic/platform=iOS Simulator",
           "build-for-testing", timeout=300)
    rid = runtime(out)
    failures = []
    for name in VISITS:
        print(name, flush=True)
        try:
            film(apps[name], gauge, rid, common, out / name)
        except Exception as err:
            print(repr(err), flush=True)
            failures.append([name, repr(err)])
    write(out / "failures.json", failures)
    assert not failures, failures


if __name__ == "__main__":
    main()
