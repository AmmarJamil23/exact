"""Record what happens at each press in a test copy of Shelf."""
from pathlib import Path
import hashlib,json,os,plistlib,re,shutil,subprocess as sp,sys,time,traceback as tb

HERE=Path(__file__).resolve().parent
ROOT=Path(os.environ["GITHUB_WORKSPACE"]).resolve()
OUT=Path(os.environ["RUNNER_TEMP"])/"results"
cells=json.loads((HERE/"revisions.json").read_bytes())

def cmd(*args):return sp.check_output(args,text=True,cwd=ROOT).strip()
def record(file, value):
    with file.open("x") as stream:json.dump(value,stream,indent=2)
def digest(path):
    with path.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

def verify(cell):
    assert cmd("git","show","-s","--format=%H %T").split()==cell["pin"]
    assert not cmd("git","ls-files","--others","--exclude-standard")
    cmd("git","diff","--quiet")
    tree=cmd("git","write-tree")
    assert tree==cell.get("test_tree",cell["pin"][1])
    return tree

def prepare(cell):
    pin,_=cell["pin"]
    cmd("git","fetch","-q","origin",pin)
    cmd("git","switch","-q","--detach",pin)
    assert not cmd("git","status","--porcelain")
    if "fixture" in cell:
        assert all(p.startswith("host/macos/tests/") for p in cell["files"])
        cmd("git","restore","--staged","--worktree","--source="+cell["fixture"],"--",*cell["files"])
        assert cell["files"]==cmd("git","diff","--cached","--name-only").splitlines()
    record(OUT/"starting.json",dict(cell=cell,tree=verify(cell),recipe=os.environ["GITHUB_SHA"]))

def observe(cell):
    stage="menus::observe_policy_while_choosing_from_the_tray"
    command=["cargo","test","--locked","-p","exact-macos","--test","appkit_hardware",
             "--","--exact",stage,"--include-ignored","--test-threads=1","--nocapture"]
    tree=verify(cell)
    start=time.time()
    path=OUT/"run.log"
    record(OUT/"command",dict(command=command,tree=tree,start=start))
    with path.open("xb") as out:
        result=sp.run(command,cwd=ROOT,stdout=out,stderr=sp.STDOUT)
    record(OUT/"process.json",dict(exit=result.returncode,log=digest(path),end=time.time()))
    result.check_returncode()
    assert tree==verify(cell)
    log=path.read_text()
    assert "1 passed; 0 failed;" in log and stage in log
    raw,=re.findall(r"(?m)^ALL_SHELF_VISITS (.+)$",log)
    visits=json.loads(raw)
    assert [v["visit"] for v in visits]==["quick","at-reading-speed","file-first"]
    assert all(v["trace"] and v["status"] for v in visits)
    binary,={v["program"] for v in visits}
    assert re.fullmatch("[0-9a-f]{64}",binary)
    record(OUT/"readings.json",visits)

if __name__=="__main__":
    _,arm,step=sys.argv
    {"prepare":prepare,"observe":observe}[step](cells[arm])
