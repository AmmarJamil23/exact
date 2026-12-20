"""Run the official iOS button suite with and without the resize fix."""
import json, os, re, subprocess as sp, time, uuid, shutil, signal
from pathlib import Path

RESULT = Path(os.environ["RUNNER_TEMP"]).resolve()/"results"
REVS = ["229a61ca9885b1f3f999f030eecd2e8942585942 aa7c6ad0e8767372f877de46c074e5832efcbf69","2862b756bd18f5f981021dc69312b8ee83d4e639 1abe455070d8c36aebd64dc51aa02a9a407b198f"]
SIM = ("xcrun", "simctl")
KIT = ("bun", "host/apple/build.mjs", "--test", "--ios", "--only", "NativeButtonsIOSTests")
MARKS = ("testContentAfterAnAnimatedResizeMatchesAFreshButton", "testAFaceIsAskedForOnlyWhenItCanHaveChanged",
         "testResizedSelectKeepsItsTitleAndIndicatorAtTheirNativeEdges")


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
    found = {m: [] for m in MARKS}
    def visit(node, path):
        name = node["name"]
        if node["nodeType"] == "Test Case" and "NativeButtonsIOSTests" in path:
            for m in found:
                if name in (m, m+"()"):
                    found[m].append(node["result"])
        for child in node.get("children", []):
            visit(child, path + [name])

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
            visit(tree, [])
    return found


def compare(rev, sim, out):
    source(rev)
    out.mkdir()
    write(out/"source.json", dict(git=rev,simulator=sim))
    rc = run(out/"suite.log", *KIT, "--sim", sim, seconds=6300)
    check_source(rev)
    found = collect(out)
    write(out/"results.json",dict(exit=rc,cases=found))
    if rev == REVS[0]:
        return rc != 0 and all(found[m]==["Failed"] for m in MARKS[:2])
    return rc == 0 and all(v==["Passed"] for v in found.values())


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
