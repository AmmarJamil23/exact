"""Verify the release apps and fold the Duo onto its cover display."""
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import plistlib
import re
import stat
import subprocess as sp
import zipfile

from build import inputs, PINS
from check import CTL, RESULTS, run, write


def require(ok, why):
    if not ok:
        raise ValueError(why)


def sha(b):
    return hashlib.sha256(b).hexdigest()


def products(artifact, digest, label, out):
    from class_table import classes
    require(sha(artifact.read_bytes()) == digest, "Artifact changed")
    with zipfile.ZipFile(artifact) as z:
        read = lambda key: json.loads(z.read(key))
        require(len(z.namelist()) == len(set(z.namelist())), "Duplicate receipt")
        pin = read("revision.json")
        require([pin["revision"], pin["tree"]] == PINS[label], "Wrong checkout")
        bundles = {}
        for path in inputs():
            case = path.name
            for filename in ("app.contract", "app.json"):
                require(z.read(case + "/" + filename) == (path / filename).read_bytes(), filename)
            config = read(case + "/app.json")
            app_id, name = config["id"], config["name"]
            app = name + ".app"
            swift = read(case + "/swift.json")
            menu = case in ("rows", "flat", "sheet", "viewless")
            require(swift["preview"] == (menu or case == "drag"),
                    f"{label} {case}: Wrong host sources")
            reply = read(case + "/product.json")
            plan = reply["result"]
            require(reply["verdict"] == "pass" and reply["exit_code"] == 0, "Build failed")
            require(reply["receipt"]["argv"][:4] == ["target/debug/exact-apple-tool", "build", "simulator", "core"], "Wrong target")
            hashes = read(case + "/bundle.json")
            write(out / (case + ".json"), hashes)
            archive = io.BytesIO(z.read(case + "/" + name + ".zip"))
            files = {}
            with zipfile.ZipFile(archive) as nested:
                for member in nested.infolist():
                    if member.is_dir():
                        continue
                    path = PurePosixPath(member.filename).relative_to(app)
                    require(".." not in path.parts and str(path) not in files and
                            stat.S_ISREG(member.external_attr >> 16), "Unsafe member")
                    files[str(path)] = nested.read(member)
            # The menu lives in a separate Swift file, outside the generated one.
            compiled = classes(files[name])
            require(compiled.count("LinkMenu") == int(menu) and
                    compiled.count("LinkMenuContainer") == int(menu and label == "trial"),
                    f"{label} {case}: Wrong linked classes")
            info = plistlib.loads(files["Info.plist"])
            require(config["app"]["id"] == app_id == plan["identifier"] ==
                    info["CFBundleIdentifier"], "Wrong app")
            require(info["CFBundleExecutable"] == name and
                    Path(plan["executable"]) == Path(plan["bundle"]) / name and
                    Path(plan["bundle"]).name == app, "Wrong binary")
            require(sum(map(len, files.values())) == plan["bundle_bytes"] and
                    len(files[name]) == plan["executable_bytes"] and
                    hashes == {k: sha(v) for k, v in files.items()}, "Incomplete release")
            bundle = out.parent / app
            bundle.mkdir()
            for path, data in files.items():
                dest = bundle / path
                dest.parent.mkdir(exist_ok=True, parents=True)
                dest.write_bytes(data)
            (bundle / name).chmod(0o755)
            bundles[case] = bundle
    write(out / "products.json", {"artifact_sha256": digest, "pin": pin})
    return bundles


def cover_flags(stderr):
    screens = [(int(w) * int(h), flag) for flag, w, h in
               re.findall(r"(--display=\d+)\s+[^\n]*?\b(\d+)x(\d+)\b", stderr)]
    require(len(screens) == 2 and screens[0][0] != screens[1][0], stderr)
    return [min(screens)[1]]


def verify_installed(device, app, app_id):
    def inventory(root):
        files = {}
        for path in root.rglob("*"):
            require(not path.is_symlink(), "Unexpected link")
            if path.is_file():
                files[str(path.relative_to(root))] = sha(path.read_bytes())
            else:
                require(path.is_dir(), str(path))
        return files

    path = sp.check_output([*CTL, "get_app_container", device, app_id, "app"], text=True).strip()
    actual = inventory(Path(path).resolve(strict=True))
    require(actual == inventory(app), f"Installed {app_id} differs from the release")
    return actual


def hinge_tool():
    release = Path(os.environ["RUNNER_TEMP"]) / "exact2"
    source = "import { compiledHingeHelper } from './scripts/duo/hinge.mjs'; console.log(compiledHingeHelper());"
    helper = Path(sp.check_output(["bun", "-e", source], cwd=release, text=True).strip())
    require(helper.is_absolute() and helper.is_file(), "No hinge helper")
    run("codesign", "--verify", "--strict", helper)
    write(RESULTS / "hinge.json", {"file": helper.name, "sha256": sha(helper.read_bytes())})
    return helper


def fold_cover(device, out, helper):
    cmd = [*CTL, "spawn", device, helper]
    run(*cmd, "fold", "0")
    run(*cmd, "orient", "portrait")
    angle = sp.check_output([*cmd, "angle"], text=True)
    (out / "degrees.txt").write_text(angle)
    require(abs(float(angle)) < 1, angle)
    probe = sp.run([*CTL, "io", device, "screenshot", out / "cover.png"], capture_output=True, text=True)
    flags = cover_flags(probe.stderr) if probe.returncode else []
    if flags:
        run(*CTL, "io", device, "screenshot", *flags, out / "cover.png")
    write(out / "screens.json", {"response": probe.stderr, "chosen": flags, "runtimes":
          json.loads(sp.check_output([*CTL, "list", "runtimes", "-j"]))})
    return flags
