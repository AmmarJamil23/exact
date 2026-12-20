"""Run the repo's cost test and exercise the timer cases on an untouched checkout."""
from hashlib import sha256
from pathlib import Path
import json,os,shutil,subprocess as sp,sys,time,traceback
from build import build

HERE=Path(__file__).resolve().parent
ARM=sys.argv[1]
PINS=json.loads((HERE/"revisions.json").read_bytes())
RELEASE=ARM in ("before","after")
ROOT=Path(os.environ["GITHUB_WORKSPACE"]).resolve(strict=True)
TEMP=Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
OUT=TEMP/"results"
os.chdir(ROOT)

def report(path,value):
    with path.open("x") as f:print(json.dumps(value,indent=2),file=f)

def exact_tree():
    current=sp.check_output(["git","log","-1","--format=%H %T"],text=True).split()
    assert current==PINS[ARM] and not sp.check_output(["git","status","--porcelain"])

def run(test,args,*,cwd=ROOT,expected=0):
    folder=OUT/test;folder.mkdir()
    start=time.monotonic()
    result=None
    try:
        with (folder/"output").open("xb") as out,(folder/"errors").open("xb") as err:
            result=sp.run(args,cwd=cwd,stdout=out,stderr=err,timeout=5400).returncode
    finally:
        report(folder/"status.json",dict(args=list(map(str,args)),exit=result,seconds=time.monotonic()-start))
    assert result in (expected if isinstance(expected,tuple) else (expected,)), (test,result)
    return folder/"output",result

def main():
    exact_tree()
    report(OUT/"product.json",dict(commit=PINS[ARM][0],tree=PINS[ARM][1],
        recipe=os.environ["GITHUB_SHA"],free_bytes=shutil.disk_usage(ROOT).free))
    shutil.copytree(HERE/"app",OUT/"inputs")
    target=ROOT/"target"
    assert not target.exists()
    os.environ["CARGO_TARGET_DIR"]=str(target)
    run("javascript",["bun","install","--frozen-lockfile"])
    run("rust",["cargo","fetch","--locked"])
    apps=["exact-cli","exact-apple-tool"] if RELEASE else ["exact-cli"]
    log,_=run("tools",["cargo","build","--locked","--offline","--message-format=json-render-diagnostics",
                         *[arg for p in apps for arg in ("-p",p)]])
    out=[json.loads(s) for s in log.read_text().splitlines()]
    units=[r for r in out if r["reason"]=="compiler-artifact"]
    assert out[-1]=={"reason":"build-finished","success":True} and units and not any(r["fresh"] for r in units)
    (cli,)= [Path(r["executable"]) for r in units if r.get("executable") and r["target"]["name"]=="exact"]
    assert cli==target/"debug/exact" and target in cli.resolve().parents
    report(OUT/"compiler.json",dict(sha256=sha256(cli.read_bytes()).hexdigest(),units=len(units)))

    def samples():
        checked,_=run("ios-check",[cli,"check","ios","--json"],cwd=HERE/"app")
        assert json.loads(checked.read_bytes())["verdict"]=="pass"
        cases=json.loads((HERE/"observed.json").read_bytes())
        log,status=run("three-clocks",[cli,"test","--json"],cwd=HERE/"app",expected=(0,1))
        r=json.loads(log.read_bytes())
        actual=dict(verdict=r["verdict"],exit_code=r["exit_code"],tests=[
            {k:v for k,v in test.items() if k!="checkpoint"} for test in r["result"]["tests"]])
        assert status==r["exit_code"]
        expected={"before":["old"],"current":["old","new"],"join":["new"],"after":["new"]}[ARM]
        match,=[k for k in expected if actual==cases[k]]
        report(OUT/"clock.json",dict(matched=match,result=actual))

    def cost():
        log,_=run("mac-cost",["cargo","test","--locked","-p","contract","--test","compile_cost","--","--test-threads=1","--show-output"])
        assert "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered" in log.read_text()

    actions={"clocks":samples,"compile cost":cost}
    if RELEASE:
        def stamp():
            folder=OUT/"release";folder.mkdir()
            build(HERE/"app",folder)
        actions["signed app"]=stamp
    problems={}
    for title,action in actions.items():
        try:
            print(ARM,title,flush=True)
            action()
        except Exception:
            problems[title]=traceback.format_exc()
        finally:exact_tree()
    report(OUT/"problems.json",problems)
    assert not problems,problems.keys()

if __name__=="__main__":main()
