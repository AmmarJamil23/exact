import ctypes as ct, errno, hashlib, json, os, plistlib, re, subprocess as sp, sys, time
from pathlib import Path

PIN = "d113d83a01848c95ca0cba1e74fa17e02b16d51d c7382786e24b7f11a475b257f46d2b019b133668"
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
            swift = once(swift, "    var configuration =", "    let done = Capture.stage(button)\n    defer { done() }\n    var configuration =")
            swift = once(swift, "    let paragraph =", "    Capture.record(button, font)\n    let paragraph =")
            swift = once(swift, "leading: CTFontGetLeading(font)", "leading: Capture.leading(CTFontGetLeading(font))")
            swift = once(swift, "let alone = fit()", "let alone = fit()\n        Capture.imageFit(button, alone)")
        if name.endswith("CalendarProbe.swift"):
            swift = once(swift, "Task { await run() }", '''Task {
      if CommandLine.arguments.contains("--fits") { await measureDates() }
      await run()
    }''')
            swift = once(swift, 'print("Calendar checks passed")', '''let passed = "Calendar checks passed"
    try! Data(passed.utf8).write(to: URL.documentsDirectory.appending(path: "calendar-ok"), options: .withoutOverwriting)
    print(passed)''')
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
        MinimumOSVersion="17.0", UIDeviceFamily=[1,2], UILaunchScreen={},
        UIApplicationSceneManifest=dict(UISceneConfigurations=dict(
            UIWindowSceneSessionRoleApplication=[dict(UISceneDelegateClassName="CalendarScene")]))), fmt=plistlib.FMT_BINARY))
    write(out / "source.json", dict(product=PIN, inputs=inputs, plist=sha(bundle / "Info.plist"),
                                    recipe=sha(Path(__file__)), requestedLocales=LOCALES))

def logged(path, *argv, timeout, cwd=None):
    start = time.time()
    rc = None
    try:
        with path.open("xb") as file:
            rc = sp.run(argv, cwd=cwd, stdout=file, stderr=sp.STDOUT, timeout=timeout).returncode
            if rc:
                raise sp.CalledProcessError(rc, argv)
    finally:
        write(path.with_suffix(".step.json"), dict(argv=list(map(str, argv)), exit=rc, start=start,
              end=time.time(), cwd=str(cwd or Path.cwd())))

def save_visit(source, dest):
    with dest.open("xb") as f:
        f.write(source.read_bytes())
    assert sha(source) == sha(dest)
    source.unlink()

def live(pid, executable):
    api = ct.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    api.proc_pidpath.argtypes = [ct.c_int, ct.c_void_p, ct.c_uint32]
    api.proc_pidpath.restype = ct.c_int
    buf = ct.create_string_buffer(4096)
    if api.proc_pidpath(pid, buf, len(buf)):
        return Path(os.fsdecode(buf.value)).resolve() == executable
    if ct.get_errno() in (errno.ENOENT, errno.ESRCH):
        return False
    raise OSError(ct.get_errno(), "Could not check the app's exit")

def end_of_launch(log, executable, bundle_id=ID):
    rows = re.findall(rb"(?m)^" + re.escape(bundle_id.encode()) + rb": (\d+)\r?$", log.read_bytes())
    assert len(rows) == 1, f"No single app PID in {log.name}"
    pid, start = int(rows[0]), time.monotonic()
    waits = 0
    while live(pid, executable):
        waits += 1
        if time.monotonic() - start > 240:
            raise TimeoutError("The probe was still running after the console detached")
        time.sleep(.25)
    write(log.with_suffix(".exit.json"), dict(pid=pid, waits=waits, seconds=time.monotonic()-start))

def fault_records(executable, begin):
    result = []
    directory = Path.home() / "Library/Logs/DiagnosticReports"
    for path in directory.glob(executable.name + "*.ips"):
        if path.stat().st_mtime < begin:
            continue
        try:
            first, rest = path.read_bytes().split(b"\n", 1)
            report = json.loads(rest)
            if Path(report["procPath"]).resolve() != executable:
                continue
            images = report["usedImages"]
            fault = report.get("faultingThread")
            own = []
            if isinstance(fault, int):
                thread = report["threads"][fault]
                for frame in thread.get("frames", []):
                    image = images[frame["imageIndex"]]
                    name = image.get("path", "")
                    if name == str(executable) or name.startswith(("/System/","/usr/lib/")):
                        own.append(dict(image=image.get("name"), uuid=image.get("uuid"),
                            offset=frame.get("imageOffset"), symbol=frame.get("symbol")))
            result.append(dict(exception=report.get("exception"), termination=report.get("termination"), frames=own))
        except (KeyError, IndexError, OSError, TypeError, ValueError):
            continue
    return result

def models_run(record, path, lang):
    assert record["runs"] == [f"sample-{i}.json" for i in range(6)]
    checks = {}
    for name in record["runs"]:
        run = json.loads((path/name).read_bytes())
        assert len(run["rows"]) == 700
        keys = {f"{place}-{model}" for model in ("known","month","january")
                for place in ("baseline","contextual","compatible","combined","parent","explicitSymbol","mounted")}
        assert keys == set(run["alternatives"])
        assert all(len(values)==700 for values in run["alternatives"].values())
        assert set(run["captures"]) == keys | {"known","month","january"}
        checks[name] = dict(
            directionMatches=run["rtl"] == (lang in {"ar","fa","he"}),
            validDatesAsExpected=all(("title" not in r) == (r["kind"] == "invalid") for r in run["rows"]),
            accessibleTitleMatches=all(r.get("title")==r.get("accessible") for r in run["rows"]),
            models=run["captures"])
    write(path/"checks.json", checks)

def admitted(sim, out):
    rev = PIN.split()[0]
    sdk = ("xcrun", "--sdk", "iphonesimulator")
    common = (*sdk, "swiftc", "-parse-as-library", "-swift-version", "5", "-sdk",
              read(*sdk, "--show-sdk-path"), "-target", "arm64-apple-ios26.0-simulator")
    result = {}
    for case in ("shipped", "with-traits", "with-leading"):
        record = out / ("buttons-" + case)
        record.mkdir()
        src = out.parent / ("button-probe-" + case)
        src.mkdir()
        paths = []
        for file in ("glass/ButtonConfiguration.swift", "glass/ButtonEnvironment.swift",
                     "tool/tests/buttons/Startup.swift", "glass/ButtonMetrics.swift",
                     "tool/tests/buttons/Probe.swift"):
            data = sp.check_output(["git","show",rev+":apple/"+file]).decode()
            if file.endswith("Metrics.swift"):
                line = "let button = UIButton(type: .system)"
                data = once(data, line, "Probe.didCapture()\n    " + line)
                if case != "shipped":
                    data = once(data, "displayScale = scale",
                                "displayScale = scale\n      button.updateTraitsIfNeeded()")
                if case == "with-leading":
                    data = once(data, "CTFontGetLeading(font)", "max(0, CTFontGetLeading(font))")
            path = src / Path(file).name
            path.write_text(data)
            paths.append(path)
        write(record/"tested.json", dict(product=PIN, inputs={p.name:sha(p) for p in paths}))
        app = src/"bin"
        try:
            logged(record/"compile.log", *common, *paths, "-o", app, timeout=180)
            logged(record/"run.log", "xcrun", "simctl", "spawn", sim, app, timeout=270)
            marker = b"BUTTON_METRICS_PASSED 7938"
            result[case] = {"matches":(record/"run.log").read_bytes().splitlines().count(marker)}
        except (OSError, sp.SubprocessError) as error:
            result[case] = {"error":repr(error)}
    write(out/"admitted-controls.json", result)
    return result["shipped"]


def visits(sim, bundle, runtime, out):
    cmd = ("xcrun", "simctl")
    logged(out / "boot.log", *cmd, "bootstatus", sim, "-b", timeout=500)
    logged(out / "install.log", *cmd, "install", sim, bundle, timeout=180)
    app = Path(read(*cmd, "get_app_container", sim, ID, "app")).resolve()
    data = Path(read(*cmd, "get_app_container", sim, ID, "data")).resolve()
    devices = (Path.home() / "Library/Developer/CoreSimulator/Devices" / sim).resolve()
    assert devices in app.parents and devices in data.parents
    documents = data / "Documents"
    executable = app / "DateFace"
    files = ["fits.json", "phase.txt", *(f"sample-{i}.json" for i in range(6))]
    assert sha(app / "DateFace") == sha(bundle / "DateFace")
    launch = (*cmd, "launch", "--terminate-running-process", "--console", sim, ID)
    os.environ["SIMCTL_CHILD_TZ"] = "UTC"
    def locale(value):
        return ["-AppleLanguages", f'("{value}")', "-AppleLocale", value.replace("-", "_")]
    failures = {}
    marker = documents / "calendar-ok"
    assert not marker.exists()
    begin = time.time()
    calendar = out / "calendar.log"
    try:
        logged(calendar, *launch, *locale("en-US"), timeout=180)
        end_of_launch(calendar, executable)
        assert marker.is_file() and devices in marker.resolve().parents, "No calendar receipt"
        save_visit(marker, out/"calendar-ok")
        assert (out/"calendar-ok").read_bytes() == b"Calendar checks passed"
    except (OSError, sp.SubprocessError, AssertionError, ValueError) as error:
        failures["calendar"] = repr(error)
        write(out/"calendar-faults.json", fault_records(executable, begin))
    for value in LOCALES:
        assert not any((documents/name).exists() for name in files)
        dest = out / value
        dest.mkdir()
        log = dest / "console.log"
        begin = time.time()
        try:
            try:
                logged(log, *launch, "--fits", *locale(value), timeout=350)
                end_of_launch(log, executable)
            finally:
                for name in files:
                    file = documents/name
                    if file.is_file() and devices in file.resolve().parents:
                        save_visit(file, dest/name)
            row = json.loads((dest/"fits.json").read_bytes())
            lang = value.split("-")[0]
            assert row["language"] == lang and row["languages"][0].split("-")[0] == lang, row["locale"]
            assert row["system"] == runtime
            models_run(row,dest,lang)
            print(value, row["locale"], row["january"], sha(dest/"fits.json"), flush=True)
        except (OSError, sp.SubprocessError, ValueError, AssertionError, KeyError) as e:
            failures[value] = repr(e)
            write(dest/"faults.json", fault_records(executable, begin))
            if not (dest/"fits.json").is_file():
                break
    if admitted(sim, out).get("matches") != 1:
        failures["shipped-buttons"] = "See the stock button run"
    import buttons_live
    windows = buttons_live.check(sim, out)
    if windows:
        failures["windows"] = windows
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
    logged(out / "compile.log", *sdk, "swiftc", "-parse-as-library", "-O", "-g", "-swift-version", "5",
           "-target", "arm64-apple-ios17.0-simulator", *sorted(src.glob("*.swift")),
           "-o", src/"DateFace", timeout=240)
    (src/"DateFace").rename(binary)
    sp.run(["codesign", "--force", "--sign", "-", bundle], check=True)
    sp.run(["codesign", "--verify", "--strict", bundle], check=True)
    write(out / "host.json", dict(
        commit=read("git", "log", "-1", "--format=%H %T", os.environ.get("GITHUB_SHA", "HEAD")),
        checkout=read("git", "log", "-1", "--format=%H %T"), product=PIN,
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
