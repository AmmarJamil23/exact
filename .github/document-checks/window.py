"""Measure the shipped .app and run the repository's AppKit window tests."""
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

def product(base, dest):
    app,=(ROOT/"target"/base).glob("*.app")
    info=plistlib.loads((app/"Contents/Info.plist").read_bytes())
    exe=app/"Contents/MacOS"/info["CFBundleExecutable"]
    cmd("codesign","--verify","--strict",str(app))
    uuids=cmd("dwarfdump","--uuid",str(exe))
    files={}
    for p in app.rglob("*"):
        assert not p.is_symlink()
        if p.is_file():files[str(p.relative_to(app))]=digest(p)
    (dest/"segments").write_text(cmd("size","-m",str(exe)))
    record(dest/"mac.json",dict(uuid=uuids,info=info,files=files,bytes=exe.stat().st_size))
    cmd("ditto","-c","-k","--keepParent",str(app),str(dest/"signed.zip"))

TESTS={
    "shelf":("menus::shelf_keeps_its_last_file_in_the_dock","macos-shelf"),
    "worker":("menus::accessory_status_window_on_worker","macos-accessory-true"),
    "ordinary":("menus::accessory_status_window_on_main","macos-accessory-false"),
    "fieldbook":("fieldbook_uses_real_appkit_editing_and_restores_the_workspace", None),
    "selection":("menus::links_select_window_support_only_when_the_target_can_open_a_window",None),
    "links":("menus::settings_link_opens_and_reuses_its_own_window","macos-link-window"),
    "identity":("package::process_identity_survives_refresh_windows_and_runtime_replacement","macos-process-identity"),
    "launch":("cold_boot::appkit_cold_boot_launch_order_and_initial_appearance",None),
    "floor":("slice1a_builds_launches_and_measures_hello_appearance_and_text_against_appkit_floor",
             "macos-slice1a-qual/hello-release"),
}
def check(arm, case, code, log):
    assert "running 1 test" in log and TESTS[case][0] in log, "did not run the selected test"
    if arm=="before":
        assert case=="launch" and code==101
        errors=re.findall(r"(?m)^.+App\.swift:\d+:\d+: error: (.+)$",log)
        assert errors==["cannot find 'registeredMacWindowCount' in scope"], "wrong failure"
        assert "compile ColdBoot harness:" in log and "0 passed; 1 failed;" in log
        return "cold start needed a window registry"
    assert code==0 and "test result: ok. 1 passed;" in log, "test failed"
    return "passed"

def run(arm,case,cell,folder):
    name,base=TESTS[case]
    command=["cargo","test","--locked","-p","exact-macos","--test","appkit_hardware",
             "--","--exact",name,"--include-ignored","--test-threads=1","--nocapture"]
    tree=verify(cell)
    start=time.time()
    file=folder/"run.log"
    with file.open("xb") as log:
        code=sp.run(command,cwd=ROOT,stdout=log,stderr=sp.STDOUT).returncode
    assert tree==verify(cell)
    record(folder/"result.json",dict(command=command,exit=code,tree=tree,log=digest(file),start=start,end=time.time()))
    try:
        return check(arm,case,code,file.read_text())
    finally:
        if base:product(base,folder)

def main(arm,stage):
    cell=cells[arm]
    if stage=="prepare":return prepare(cell)
    queue={
        "stock":{"first":["launch"],"windows":["worker","ordinary"]},
        "settings":{"first":["launch"],"windows":["worker","ordinary"]},
        "before":{"first":["launch"]},
        "after":{"first":["launch","floor"],"windows":["shelf","links","worker","ordinary","identity","fieldbook","selection"]},
    }[arm][stage]
    out=OUT/stage
    out.mkdir()
    for f in ("starting.json","machine"):shutil.copyfile(OUT/f,out/f)
    results={}
    failed=[]
    for case in queue:
        print(arm,case,flush=True)
        folder=out/case
        folder.mkdir()
        try:results[case]=run(arm,case,cell,folder)
        except Exception:
            results[case]=tb.format_exc()
            failed.append(case)
    record(out/"finished.json",dict(tree=verify(cell),results=results))
    if stage=="windows" and arm=="after":
        name="host-options.log"
        command=["cargo","test","--locked","-p","exact-macos","--test","workspace",
                 "--","--include-ignored","--test-threads=1","--nocapture"]
        with (out/name).open("xb") as log:code=sp.run(command,cwd=ROOT,stdout=log,stderr=sp.STDOUT).returncode
        record(out/"host-options.json",dict(tree=verify(cell),command=command,exit=code,log=digest(out/name)))
        if code:failed.append("host options")
    if failed:raise SystemExit(", ".join(failed))

if __name__=="__main__":main(*sys.argv[1:])
