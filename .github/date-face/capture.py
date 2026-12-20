import hashlib, json, os, plistlib, re, subprocess as sp, sys, time
from pathlib import Path

PIN = "1df4615c07746ab2bfdbee7ed59280eb332a5fd4 f613cd49e220f5e59c7270596bfe62eac8a20e2d"
FILES = ("scene/PickerValue.swift", "swift/PickerButton.swift", "swift/DatePicker.swift",
         "glass/ButtonConfiguration.swift", "glass/ButtonMetrics.swift", "tool/tests/CalendarProbe.swift")
HERE = Path(__file__).resolve().parent
ID = "org.example.dateface"
LOCALES = ["en-US","de-DE","fr-FR","ar-SA","he-IL","ko-KR","ja-JP","th-TH","ru-RU","fa-IR","hi-IN","bn-BD","es-ES","zh-TW","fi-FI","cy-GB"]

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def write(path, value):
    with path.open("x") as f:
        json.dump(value, f, ensure_ascii=False, indent=2)

def read(*args):
    return sp.check_output(args, timeout=60).decode().strip()

def once(body, old, new):
    assert body.count(old) == 1, old
    return body.replace(old, new)

def prepare(src, bundle, out):
    rev, _ = PIN.split()
    assert read("git", "log", "-1", "--format=%H %T", rev) == PIN
    src.mkdir()
    bundle.mkdir()
    inputs = {}
    for name in FILES:
        content = sp.check_output(["git", "show", f"{rev}:apple/{name}"])
        original = hashlib.sha256(content).hexdigest()
        swift = content.decode()
        dest = src / Path(name).name
        if name.endswith("ButtonMetrics.swift"):
            swift = once(swift, "[1, 6, 8].contains", "[2].contains")
            swift = once(swift, "func fit() -> CGSize {", "func fit() -> CGSize {\n      Capture.fit()")
        if name.endswith("CalendarProbe.swift"):
            dest = src / "main.swift"
            swift = once(swift, "Task { await run() }", '''Task {
      if CommandLine.arguments.contains("--fits") { await measureDates() }
      await run()
    }''')
        dest.write_text(swift)
        inputs[name] = dict(original=original, staged=sha(dest))
    for name in ("Corpus.swift", "Fit.swift"):
        (src / name).write_bytes((HERE / name).read_bytes())
        inputs[name] = sha(src / name)
    lang = [s.split("-")[0] if s != "zh-TW" else "zh-Hant" for s in LOCALES]
    (bundle / "Info.plist").write_bytes(plistlib.dumps(dict(
        CFBundleExecutable="DateFace", CFBundleIdentifier=ID, CFBundleName="DateFace",
        CFBundleDevelopmentRegion="en", CFBundleLocalizations=lang, CFBundleAllowMixedLocalizations=True,
        CFBundlePackageType="APPL", CFBundleVersion="1", CFBundleShortVersionString="1.0",
        CFBundleSupportedPlatforms=["iPhoneSimulator"], LSRequiresIPhoneOS=True,
        MinimumOSVersion="17.0", UIDeviceFamily=[1,2], UILaunchScreen={}), fmt=plistlib.FMT_BINARY))
    write(out / "source.json", dict(product=PIN, inputs=inputs, plist=sha(bundle / "Info.plist"),
                                    recipe=sha(Path(__file__)), requestedLocales=LOCALES))

def logged(path, *argv, timeout):
    start = time.time()
    rc = None
    try:
        with path.open("xb") as file:
            rc = sp.run(argv, stdout=file, stderr=sp.STDOUT, timeout=timeout).returncode
            if rc:
                raise sp.CalledProcessError(rc, argv)
    finally:
        write(path.with_suffix(".step.json"), dict(argv=list(map(str, argv)), exit=rc, start=start, end=time.time()))

def save_visit(source, dest):
    with dest.open("xb") as f:
        f.write(source.read_bytes())
    assert sha(source) == sha(dest)
    source.unlink()

def visits(sim, bundle, runtime, out):
    cmd = ("xcrun", "simctl")
    logged(out / "boot.log", *cmd, "bootstatus", sim, "-b", timeout=500)
    logged(out / "install.log", *cmd, "install", sim, bundle, timeout=180)
    app = Path(read(*cmd, "get_app_container", sim, ID, "app")).resolve()
    data = Path(read(*cmd, "get_app_container", sim, ID, "data")).resolve()
    devices = (Path.home() / "Library/Developer/CoreSimulator/Devices" / sim).resolve()
    assert devices in app.parents and devices in data.parents
    file = data / "Documents" / "fits.json"
    assert sha(app / "DateFace") == sha(bundle / "DateFace")
    launch = (*cmd, "launch", "--terminate-running-process", "--console", sim, ID)
    os.environ["SIMCTL_CHILD_TZ"] = "UTC"
    def locale(value):
        return ["-AppleLanguages", f'("{value}")', "-AppleLocale", value.replace("-", "_")]
    logged(out / "calendar.log", *launch, *locale("en-US"), timeout=180)
    assert b"Calendar checks passed" in (out / "calendar.log").read_bytes().splitlines()
    failures = {}
    for value in LOCALES:
        assert not file.exists()
        dest = out / f"{value}.json"
        try:
            try:
                logged(out / f"{value}.log", *launch, "--fits", *locale(value), timeout=240)
            finally:
                if file.is_file() and devices in file.resolve().parents:
                    save_visit(file, dest)
            row = json.loads(dest.read_bytes())
            lang = value.split("-")[0]
            assert row["language"] == lang and row["languages"][0].split("-")[0] == lang, row["locale"]
            assert row["system"] == runtime and len(row["runs"]) == 6
            assert all(r["rtl"] == (lang in {"ar","fa","he"}) and len(r["rows"]) == 700 for r in row["runs"])
            print(value, row["locale"], row["january"], sha(dest), flush=True)
        except (OSError, sp.SubprocessError, ValueError, AssertionError, KeyError) as e:
            failures[value] = repr(e)
            if value == LOCALES[0] and not dest.is_file():
                break
    write(out / "failed.json", failures)
    assert not failures, failures

def main():
    runtime, temp = sys.argv[1:]
    root = Path(temp).resolve()
    out = root / "date-results"
    out.mkdir()
    src = root / "fit-input"
    bundle = root / "DateFace.app"
    prepare(src, bundle, out)
    if runtime == "--prepare":
        return
    assert runtime in {"26.5", "27.2"}
    version = read("xcodebuild", "-version")
    assert version.splitlines()[0] == f"Xcode {runtime}", version
    installed = json.loads(read("xcrun","simctl","list","runtimes","-j"))["runtimes"]
    write(out / "installed.json", installed)
    rid = "com.apple.CoreSimulator.SimRuntime.iOS-" + runtime.replace(".", "-")
    phone = "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"
    match, = [row for row in installed if row["identifier"] == rid and row["isAvailable"]]
    binary = bundle / "DateFace"
    sdk = ("xcrun", "--sdk", "iphonesimulator")
    logged(out / "compile.log", *sdk, "swiftc", "-O", "-swift-version", "5",
           "-target", "arm64-apple-ios17.0-simulator", *sorted(src.glob("*.swift")),
           "-o", binary, timeout=240)
    sp.run(["codesign", "--force", "--sign", "-", bundle], check=True)
    sp.run(["codesign", "--verify", "--strict", bundle], check=True)
    write(out / "host.json", dict(commit=read("git","log","-1","--format=%H %T"), product=PIN,
        machine=read("uname","-m"), mac=read("sw_vers"), xcode=version, sdk=read(*sdk,"--show-sdk-version"),
        target=phone, runtime=match, binary=sha(binary)))
    cmd = ("xcrun","simctl")
    sim = read(*cmd, "create", f"Date titles {os.getpid()}", phone, rid)
    assert re.fullmatch("[A-Fa-f0-9-]{36}", sim)
    try:
        visits(sim, bundle, runtime, out)
    finally:
        logged(out / "release.log", *cmd, "delete", sim, timeout=180)

if __name__ == "__main__":
    main()
