"""Check compilation and both lifecycle tests with the actual app header."""
from pathlib import Path
import json, os, re, subprocess as sp, sys, uuid
from receipts import sha, read, logged, write
from cold import SIM, devices, fresh_phone

HERE = Path(__file__).resolve().parent
PRODUCT = Path("apple/swift/OriginStartup.swift")
TEST = Path("apple/tool/tests/origin_prelayout_parked.rs")
BRIDGE = Path("apple/include/Origin.h")
ERROR = "cannot find type 'ExactOriginStatus' in scope"
PINS = json.loads((HERE / "source.json").read_bytes())


def clean():
    assert not read("git", "status", "--porcelain")
    assert read("git", "log", "-1", "--format=%H %T").split() == PINS["ready"]


def main(out):
    clean()
    out.mkdir()
    cmd = ["cargo", "test", "--locked", "--offline", "-p", "exact-apple-tool", "--test",
           "origin_prelayout_parked", "--no-run", "--message-format=json"]
    logged(out / "units.log", *cmd, timeout=3600)
    units = [json.loads(x) for x in (out / "units.log").read_text().splitlines() if x.startswith('{"reason":')]
    binary, = [Path(u["executable"]) for u in units if u.get("executable")
               and u["target"]["src_path"] == str(TEST.resolve())]
    write(out / "suite.json", dict(binary=sha(binary), pins=PINS, test=sha(TEST),
                                   xcode=read("xcodebuild", "-version"), recipe=os.environ["GITHUB_SHA"]))
    fixed = PRODUCT.read_bytes()
    stock = sp.check_output(["git", "show", f'{PINS["archive"][0]}:{PRODUCT}'])
    assert fixed.count(b"ExactOriginProgress") == 1 and stock.count(b"ExactOriginStatus") == 1
    assert stock.replace(b"ExactOriginStatus", b"ExactOriginProgress") == fixed
    runtimes = json.loads(read(*SIM, "list", "runtimes", "-j"))["runtimes"]
    ios, = [r for r in runtimes if r["version"] == "26.5" and r["isAvailable"]
            and r["identifier"].startswith("com.apple.CoreSimulator.SimRuntime.iOS-")]
    write(out / "runtime.json", ios)
    used = {uuid.UUID(d["udid"]) for group in devices().values() for d in group}
    test = "origin_startup_parks_ready_session_before_layout_and_frees_on_disconnect"
    with fresh_phone(out / "iPhone", ios["identifier"], used) as unit:
        clean()
        logged(out / "fixed.log", binary, "--test-threads=1", "--nocapture", timeout=1200)
        log = (out / "fixed.log").read_text()
        exits = re.findall(r"Simulator ([0-9A-Fa-f-]+) exited with exit status: (\d+)\.", log)
        assert "2 passed; 0 failed; 0 ignored;" in log
        assert [device for device, _ in exits] == [unit, unit], exits
        good, leak = (int(rc) for _, rc in exits)
        assert good == 0 and leak != 0, exits
    clean()
    try:
        PRODUCT.write_bytes(stock)
        try:
            logged(out / "stock.log", binary, "--exact", test, "--nocapture", timeout=600)
        except sp.CalledProcessError as failed:
            assert failed.returncode == 101
        else:
            raise RuntimeError("the test missed the bad type")
    finally:
        assert PRODUCT.read_bytes() == stock
        PRODUCT.write_bytes(fixed)
        clean()
    log = (out / "stock.log").read_text()
    errors = re.findall(r"^/.+?\.swift:\d+:\d+: error: (.+)", log, re.M)
    assert set(errors) == {ERROR} and "0 passed; 1 failed;" in log
    write(out / "result.json", dict(iPhone=unit, simulator=exits, before=errors, header=sha(BRIDGE)))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
