"""Run the official iOS button suite with and without the resize fix."""
import hashlib, json, os, re, subprocess as sp, time, uuid, shutil, signal
from pathlib import Path

RESULT = Path(os.environ["RUNNER_TEMP"]).resolve()/"results"
REVS = [
    "c89ca83411be0985aa34f91dade734c5a41eae3b fad08a812a82a7961ccb01591e3c159235b5702d",
    "bf0dfb0da7a33ef6e50794643ca06a52d2c878e0 b482263f441afefea0a5dd50d5baa9e12046938a"
]
SIM = ("xcrun", "simctl")
KIT = ("bun", "host/apple/build.mjs", "--test", "--ios", "--only", "NativeButtonsIOSTests")
MARKS = ("testContentAfterAnAnimatedResizeMatchesAFreshButton", "testAFaceIsAskedForOnlyWhenItCanHaveChanged",
         "testSelectAlignmentMovesItsNativeTitleWithoutRebuildingTheMenu")


def read(*cmd):
    return sp.check_output(cmd, text=True, timeout=180).strip()


def write(file, value):
    with file.open("x") as f:
        json.dump(value, f, indent=2)


def run(log, *cmd, seconds):
    start, status, before = time.time(), None, shutil.disk_usage(".").free
    try:
        with log.open("xb") as f:
            with sp.Popen(cmd,stdin=sp.DEVNULL,stdout=f,stderr=sp.STDOUT,start_new_session=True) as proc:
                try:
                    status=proc.wait(timeout=seconds)
                except sp.TimeoutExpired:
                    os.killpg(proc.pid, signal.SIGKILL)
                    raise
    finally:
        write(log.with_suffix(".step.json"), dict(argv=cmd,start=start,end=time.time(),exit=status,
              freeBefore=before,freeAfter=shutil.disk_usage(".").free))
    return status


def source(pin):
    read("git", "switch", "--detach", pin.split()[0])
    check_source(pin)


def check_source(pin):
    assert read("git", "log", "-1", "--format=%H %T") == pin
    assert not read("git", "status", "--porcelain")


def collect(directory):
    found = {}
    def visit(node):
        if node["nodeType"] == "Test Case":
            name = node["nodeIdentifier"]
            assert name not in found
            found[name] = node["result"]
        for child in node.get("children", []):
            visit(child)

    log = (directory/"suite.log").read_text(errors="replace")
    paths = dict.fromkeys(re.findall(r"(?m)^\s*(/[^\n]+\.xcresult)\s*$", log))
    start = int(json.loads((directory/"suite.step.json").read_text())["start"])
    summaries = []
    for i,path in enumerate(paths):
        place = Path(path).resolve(strict=True)
        assert place.is_dir() and place.suffix == ".xcresult" and place.stat().st_ctime >= start
        assert place.parts[-3:-1] == ("Logs","Test") and place.name.startswith("Test")
        data = read("xcrun", "xcresulttool", "get", "test-results", "tests", "--path", path)
        result = json.loads(data)
        write(directory/f"tests-{i}.json", result)
        summaries.append(result)
    for result in summaries:
        for tree in result["testNodes"]:
            visit(tree)
    return found


def compare(rev, sim, out):
    source(rev)
    out.mkdir()
    write(out/"source.json", dict(git=rev,simulator=sim))
    rc = run(out/"suite.log", *KIT, "--sim", sim, seconds=6300)
    check_source(rev)
    found = collect(out)
    write(out/"results.json",dict(exit=rc,cases=found))
    return as_expected(rev == REVS[0], rc, found)


def as_expected(before, rc, cases):
    names = "\n".join(sorted(cases)).encode()
    if hashlib.sha256(names).hexdigest() != "7fff067d1e03356e6f89f06d6bb601f4ca9971b9ffb6b0ad972a626a692a2bc1":
        return False
    rest = dict(cases)
    face, inspector, menu = [rest.pop("NativeButtonsIOSTests/"+m+"()") for m in MARKS]
    if menu != "Passed" or any(v != "Passed" for v in rest.values()):
        return False
    if before:
        # The released-app film checks the original rotation, on its reported OS.
        return rc != 0 and inspector == "Failed" and face in ("Passed", "Failed")
    return rc == 0 and inspector == face == "Passed"


def main():
    RESULT.mkdir()
    lab = read("git","log","-1","--format=%H %T")
    assert lab.split()[0] == os.environ["GITHUB_SHA"]
    source(REVS[0])
    os.environ.update(EXACT=str(Path.cwd()), EXACT_FEEDBACK="0")
    tools = str(Path(__file__).with_name("native-tools.sh"))
    assert run(RESULT/"bun.log","bun","install","--frozen-lockfile",seconds=600)==0
    assert run(RESULT/"setup.log","bash",tools,seconds=1200)==0
    runtime = "com.apple.CoreSimulator.SimRuntime.iOS-27-2"
    target, = [r for r in json.loads(read(*SIM,"list","runtimes","-j"))["runtimes"]
               if r["identifier"] == runtime and r["isAvailable"]]
    sim = read(*SIM,"create","Button widths "+uuid.uuid4().hex,
               "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro",runtime)
    uuid.UUID(sim)
    try:
        write(RESULT/"host.json",dict(lab=lab,computer=read("sw_vers"),simulator=sim,runtime=target,
              tools=Path(os.environ["RUNNER_TEMP"],"host.txt").read_text()))
        assert run(RESULT/"boot.log",*SIM,"bootstatus",sim,"-b",seconds=600)==0
        cases = {}
        for arm,rev in zip(("before","after"),REVS):
            try:
                cases[arm]=compare(rev,sim,RESULT/arm)
            except sp.TimeoutExpired:
                raise
            except (sp.CalledProcessError, ValueError, KeyError, AssertionError) as err:
                cases[arm]=False
                write(RESULT/(arm+".fault.json"),dict(fault=repr(err)))
        write(RESULT/"comparison.json",cases)
        assert all(cases.values()),cases
    finally:
        assert run(RESULT/"delete.log",*SIM,"delete",sim,seconds=300)==0


if __name__ == "__main__":
    main()
