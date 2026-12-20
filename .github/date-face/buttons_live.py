import hashlib
import json
from pathlib import Path
import plistlib
import subprocess as sp
import time

from capture import HERE, PIN, end_of_launch, fault_records, logged, once, read, sha, write

ID = "org.example.firstbuttons"
MODELS = ("shipped", "traits", "leading", "mounted")
FILES = ("glass/ButtonConfiguration.swift", "glass/ButtonEnvironment.swift", "glass/ButtonMetrics.swift",
         "tool/tests/buttons/Startup.swift", "tool/tests/buttons/Probe.swift")


def stage(file, source):
    if file.endswith("Metrics.swift"):
        needle = "let button = UIButton(type: .system)"
        source = once(source, needle, "Probe.didCapture()\n    " + needle)
        source = once(source, "    var configuration =",
                      "    Report.beginCapture(button)\n    defer { button.removeFromSuperview() }\n    var configuration =")
        source = once(source, "    let paragraph =", "    Report.captured(face, traits, button, font)\n    let paragraph =")
        return once(source, "leading: CTFontGetLeading(font)", "leading: Report.leading(CTFontGetLeading(font))")
    if file.endswith("Probe.swift"):
        source = once(source, "@main ", "")
        source = once(source, "static func main() async {",
                      "static func run(in root: UIView) async {\n    Report.container = root")
        needle = "let container = UIView(frame: CGRect(x: 0, y: 0, width: 390, height: 900))"
        source = once(source, needle, needle + "\n    root.addSubview(container)\n    Report.container = container")
        move = "container.addSubview(oracle)"
        source = once(source, "            " + move + "\n", "")
        point = "oracle.configuration = config"
        source = once(source, point, point + "\n            " + move)
        source = once(source, "oracle.titleLabel!.frame", "String(describing: oracle.titleLabel?.frame)")
        point = "oracle.removeFromSuperview()"
        source = once(source, point, """Report.record(
              category, face, text, image, width, config, oracle, mounted,
              natural.size, unconstrained, first, expected, baseline, mountedFit)
            """ + point)
        point = "if failures > 0"
        source = once(source, point, "Report.finish(checks, maxError, failures)\n    " + point)
        return source.replace("print(", "Report.line(")
    return source


def prepare(src, app, out):
    src.mkdir()
    app.mkdir()
    names = {}
    rev, tree = PIN.split()
    assert read("git", "rev-parse", rev + "^{tree}") == tree
    for file in FILES:
        raw = sp.check_output(["git", "show", rev + ":apple/" + file])
        p = src / Path(file).name
        p.write_text(stage(file, raw.decode()))
        names[file] = [hashlib.sha256(raw).hexdigest(), sha(p)]
    p = src / "ButtonWindow.swift"
    p.write_bytes((HERE / p.name).read_bytes())
    write(out / "inputs.json", dict(source=PIN, inputs=names, scene=sha(p)))
    (app / "Info.plist").write_bytes(plistlib.dumps(dict(
        CFBundleExecutable="ButtonWindow", CFBundleIdentifier=ID, CFBundleName="ButtonWindow",
        CFBundlePackageType="APPL", CFBundleVersion="1", CFBundleShortVersionString="1",
        CFBundleSupportedPlatforms=["iPhoneSimulator"], UILaunchScreen={}, MinimumOSVersion="26.0",
        UIDeviceFamily=[1, 2], UIApplicationSceneManifest=dict(UISceneConfigurations=dict(
            UIWindowSceneSessionRoleApplication=[dict(UISceneDelegateClassName="ButtonScene")]))
    ), fmt=plistlib.FMT_BINARY))


def check(sim, results):
    out = results / "window"
    out.mkdir()
    src, app = [results.parent / name for name in ("buttons-input", "ButtonWindow.app")]
    prepare(src, app, out)
    exe = app / "ButtonWindow"
    sdk = ("xcrun", "--sdk", "iphonesimulator")
    logged(out / "compile.log", *sdk, "swiftc", "-parse-as-library", "-swift-version", "5",
           "-target", "arm64-apple-ios26.0-simulator", *sorted(src.glob("*.swift")), "-o", exe,
           timeout=300)
    read("codesign", "--force", "--sign", "-", app)
    read("codesign", "--verify", "--strict", app)
    cmd = ("xcrun", "simctl")
    logged(out / "install.log", *cmd, "install", sim, app, timeout=180)
    folder = (Path.home() / "Library/Developer/CoreSimulator/Devices" / sim).resolve()

    def container(kind):
        path = Path(read(*cmd, "get_app_container", sim, ID, kind)).resolve()
        assert folder in path.parents
        return path

    binary = container("app") / exe.name
    assert sha(binary) == sha(exe)
    documents = container("data") / "Documents"
    failed = {}
    for model in MODELS:
        record = out / model
        record.mkdir()
        source = documents / (model + ".json")
        log = record / "console.log"
        start = time.time()
        try:
            assert not source.exists()
            logged(log, *cmd, "launch", "--console", "--terminate-running-process",
                   sim, ID, "--model", model, timeout=600)
            end_of_launch(log, binary, ID)
            assert source.is_file() and folder in source.resolve().parents
            with (record / source.name).open("xb") as copy:
                copy.write(source.read_bytes())
            assert sha(record / source.name) == sha(source)
            found = json.loads(source.read_bytes())
            assert found["model"] == model and found["cases"] == len(found["rows"]) == 7938
            write(record / "checks.json", dict(binary=sha(binary), result=sha(source),
                  failures=found["failures"], worst=found["maxErrorPx"]))
        except Exception as err:
            failed[model] = repr(err)
            write(record / "errors.json", fault_records(binary, start))
    write(out / "incomplete.json", failed)
    return failed
