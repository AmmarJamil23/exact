"""Compare the first response of unmodified releases, lab copies and Apple's controls."""
import json,os,plistlib,re,shutil,subprocess as sp,sys,traceback,uuid
from pathlib import Path
from zipfile import ZipFile
from setup import prepare as project

HERE=Path(__file__).resolve().parent
TEMP=Path(os.environ["RUNNER_TEMP"])
OUT=TEMP/"observations"

def extend(path,old,new):
    body=path.read_text()
    assert body.count(old)==1
    path.write_text(body.replace(old,new))

def setup():
    project()
    driver=HERE/"Observe.swift"
    hook="default: done = try savedStep(app, verb, rest)"
    extend(driver,hook,'case "column": done = try pressColumn(app,rest)\n      '+hook)
    with driver.open("a") as file:file.write("\n"+(HERE/"Press.swift").read_text())
if __name__=="__main__" and sys.argv[1:]==["prepare"]:
    setup()
    sys.exit(0)

import copies
from cold import SIM,PHONE,devices,fresh_phone,tree
from receipts import logged,read,sha,write
from process import live_app
from screens import pictures
COMMAND = ["xcodebuild", "-project", HERE / "Observe.xcodeproj", "-scheme", "Observe",
           "-derivedDataPath", HERE / "tests", "-jobs","1","-parallel-testing-enabled","NO",
           "ARCHS=arm64","CODE_SIGNING_ALLOWED=NO"]

def apps():
    root=HERE/"apps"
    products={k:copies.release(TEMP/"originals",k,root/k) for k in ("stock","fixed")}
    report=TEMP/"manifests/bundles.json"
    assert sha(report)==os.environ["MANIFEST"]
    inventory=json.loads(report.read_bytes())
    assert inventory["inputs"]==copies.PINS and inventory["recipe"]==os.environ["COPY_REV"]
    for arm,record in inventory["packages"].items():
        role="native" if arm=="native" else arm+"-copy"
        archive=TEMP/"copies"/(arm+".zip")
        assert sha(archive)==record["archive"]
        name="NativeButtons" if arm=="native" else "Buttons"
        app=root/role/(name+".app")
        remaining={app.name+"/"+k:d for k,d in record["files"].items()}
        with ZipFile(archive) as z:
            for item in z.infolist():
                want=remaining.pop(item.filename)
                p=app.parent/item.filename
                assert p.resolve().is_relative_to(app.resolve())
                p.parent.mkdir(parents=True,exist_ok=True)
                with p.open("xb") as file:file.write(z.read(item))
                assert sha(p)==want
        assert not remaining
        (app/name).chmod(0o755)
        products[role]=app
    for app in products.values():copies.verify(app)
    return products

def drive(unit,role,app,category,height,d):
    d.mkdir(parents=True)
    info=plistlib.loads((app/"Info.plist").read_bytes())
    identifier=info["CFBundleIdentifier"]
    logged(d/"install.log",*SIM,"install",unit,app,timeout=150)
    try:
        return observe(unit,role,app,category,height,d,info,identifier)
    finally:
        # A second install of the same bundle ID can reuse files from the first.
        logged(d/"remove.log",*SIM,"uninstall",unit,identifier,timeout=150)

def observe(unit,role,app,category,height,d,info,identifier):
    def check_size(phase):
        path=d/(phase+".log")
        logged(path,*SIM,"ui",unit,"content_size",timeout=180)
        assert path.read_text().strip()==category
    check_size("before")
    installed=Path(read(*SIM,"get_app_container",unit,identifier,"app")).resolve()
    copies.verify(installed)
    actual,want=tree(installed),tree(app)
    hashes={str(p.relative_to(installed)):sha(p) for p in installed.rglob("*") if p.is_file()}
    write(d/"installed.json",dict(unit=unit,role=role,bundle=identifier,folder=str(installed),
        files=hashes,tree=actual,expected=want,category=category))
    assert actual==want
    raw=HERE/"raw"/category/role/"drive.log"
    raw.parent.mkdir(parents=True)
    result=raw.with_suffix(".xcresult")
    script=["activate","column "+str(height),"quit"]
    os.environ.update(TEST_RUNNER_ACCOUNT_APP=identifier,TEST_RUNNER_ACCOUNT_SCRIPT=";".join(script))
    try:
        with live_app(unit,identifier,installed/info["CFBundleExecutable"],d,abrupt=False):
            logged(raw,*COMMAND,"-destination","id="+unit,"-resultBundlePath",result,
                "test-without-building","-only-testing:Observe/Observe/testScript",timeout=900)
    finally:
        if raw.is_file():
            shutil.copyfile(raw.with_suffix(".step.json"),d/"test.json")
            lines=raw.read_text(errors="replace")
            def rows(kind):return [json.loads(s) for s in re.findall("PRESS "+kind+" (.+)$",lines,re.M)]
            frames=rows("FRAME")
            ended=re.findall("PRESS PHOTO (stopped)$",lines,re.M)
            steps=re.findall(r"ACCOUNT STEP \d+\.\d+s (.*)$",lines,re.M)
            write(d/"on-phone.json",rows("OS"))
            write(d/"seen.json",dict(frames=frames,stopped=rows("STOP"),steps=steps))
            if result.is_dir() and (frames or ended):
                pictures(unit,result,{"Press-"+f["name"] for f in frames}|{"Press-"+e for e in ended},d)
    system,=rows("OS")
    assert uuid.UUID(system["phone"])==uuid.UUID(unit) and system["version"]=="27.2.0"
    build=json.loads((OUT/"runtime.json").read_bytes())["build"]
    assert system["system"].endswith("(Build "+build+")"), system
    check_size("after")
    assert steps==script and not ended
    if role=="native":
        data=Path(read(*SIM,"get_app_container",unit,identifier,"data"))
        receipt=data/"Documents/first-frame.json"
        assert receipt.stat().st_mtime>=json.loads((d/"launch.json").read_bytes())["requested"]
        actual=json.loads(receipt.read_bytes())
        write(d/"control.json",actual)
        return frames[0]["buttons"]["save"][3]

def main():
    OUT.mkdir()
    ready=apps()
    logged(OUT/"compile.log",*COMMAND,"-destination","generic/platform=iOS Simulator","build-for-testing",timeout=300)
    runtime="com.apple.CoreSimulator.SimRuntime.iOS-27-2"
    inventory=json.loads(read(*SIM,"list","runtimes","-j"))["runtimes"]
    installed=[r for r in inventory if r["version"]=="27.2" and r["identifier"]==runtime
               and r["isAvailable"] and "arm64" in r["supportedArchitectures"]]
    write(OUT/"installed.json",installed)
    assert installed
    build,=set(r["buildversion"] for r in installed)
    write(OUT/"runtime.json",dict(os=runtime,model=PHONE,build=build,xcode=read("xcodebuild","-version"),
        revision=os.environ["GITHUB_SHA"],driver=sha(HERE/"Observe.swift"),commits={k:copies.PINS[k]["source"] for k in ("stock","fixed")}))
    used={uuid.UUID(d["udid"]) for group in devices().values() for d in group}
    errors={}
    with fresh_phone(OUT/"template",runtime,used) as template:
        logged(OUT/"shutdown.log",*SIM,"shutdown",template,timeout=300)
        for category in ("accessibility-extra-large","large"):
            dest=OUT/category
            with fresh_phone(dest,runtime,used,template) as unit:
                logged(dest/"size.log",*SIM,"ui",unit,"content_size",category,timeout=120)
                height="native"
                for role in ("native","stock","fixed","stock-copy","fixed-copy"):
                    print(category,role,height,flush=True)
                    try:
                        result=drive(unit,role,ready[role],category,height,dest/role)
                        if role=="native":
                            assert isinstance(result,(int,float)) and result>6
                            height=result
                    except Exception as e:
                        where=[(Path(f.filename).name,f.lineno,f.name) for f in traceback.extract_tb(e.__traceback__)]
                        fault=dict(kind=type(e).__name__,where=where)
                        write(dest/(role+"-error.json"),fault)
                        errors[category+"/"+role]=fault
                        if role=="native":break
    write(OUT/"problems.json",errors)
    assert not errors,list(errors)
if __name__=="__main__":main()
