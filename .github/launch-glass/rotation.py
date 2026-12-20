from hashlib import sha256
import json, plistlib, subprocess, sys
from pathlib import Path

bundle, expected = Path(sys.argv[1]), sys.argv[2]
data = (bundle / "Info.plist").read_bytes()
info = plistlib.loads(data)
program = info["CFBundleExecutable"]
assert Path(program).name == program
binary = bundle / program
directions = info.get("UISupportedInterfaceOrientations~iphone", info.get("UISupportedInterfaceOrientations", []))
assert {"UIInterfaceOrientation" + key for key in ("Portrait", "LandscapeLeft", "LandscapeRight")} <= set(directions)
assert info["CFBundleIdentifier"] == expected
assert 1 in info["UIDeviceFamily"] and "iPhoneSimulator" in info["CFBundleSupportedPlatforms"]

def tool(*args):
    return subprocess.check_output(["xcrun", *args, binary], text=True).strip()

archs = tool("lipo", "-archs").split()
assert "arm64" in archs
print(json.dumps(dict(
    plist=sha256(data).hexdigest(), executable=sha256(binary.read_bytes()).hexdigest(),
    size=binary.stat().st_size, image=program, directions=directions, minimum=info["MinimumOSVersion"],
    archs=archs, build=tool("vtool", "-show-build"), segments=tool("size", "-m")
), indent=2))
