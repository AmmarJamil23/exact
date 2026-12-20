"""Read the first assigned and committed date boxes, then change the loan by touch."""
import json,os,plistlib,re,shutil,stat,subprocess as sp,time,traceback,uuid
from pathlib import Path, PurePosixPath
from zipfile import ZipFile
from cold import SIM,PHONE,devices,fresh_phone
from receipts import logged,read,sha,write
from process import live_app
from screens import record

HERE=Path(__file__).resolve().parent
TEMP=Path(os.environ["RUNNER_TEMP"])
OUT=TEMP/"results"
BUNDLE="org.example.loans"
STAGES=["borrowed","narrow","short-loan","may","may-fourth","empty","empty-wide","no-selection","cancelled"]
TEST=["xcodebuild","-project",HERE/"Observe.xcodeproj","-scheme","Observe",
      "-derivedDataPath",HERE/"tests","-jobs","1","-parallel-testing-enabled","NO",
      "ARCHS=arm64","CODE_SIGNING_ALLOWED=NO"]

def checked(app,release):
    files={}
    for p in app.rglob("*"):
        assert not p.is_symlink()
        if p.is_file():files[str(p.relative_to(app))]=sha(p)
        else:assert p.is_dir()
    assert files==release["files"]
    info=plistlib.loads((app/"Info.plist").read_bytes())
    assert [info["CFBundleIdentifier"],info["CFBundleExecutable"]]==[BUNDLE,"Loans"]
    assert read("dwarfdump","--uuid",app/"Loans").split()[:3]==["UUID:",release["uuid"],"(arm64)"]
    read("codesign","--verify","--strict",app)
    return files

def unpack(dest,signed,info):
    dest.mkdir()
    app=signed/"loans"
    book=app/"Loans.zip"
    assert sha(book)==info["app"]["zip_sha256"]
    assert (signed/"recipe").read_text().split()==info["recipe"]
    assert json.loads((signed/"source.json").read_bytes())["pin"].split()==info["exact"]
    assert sha(app/"app.contract")==info["example_contract"]
    with ZipFile(book) as z:
        for f in z.infolist():
            path=PurePosixPath(f.filename)
            assert ".." not in path.parts and not path.is_absolute() and not stat.S_ISLNK(f.external_attr>>16)
    read("ditto","-x","-k",book,dest)
    installed=dest/"Loans.app"
    checked(installed,info["app"])
    return installed

def flush(unit,token,out,device,original,identity,observing):
    path=Path(read(*SIM,"get_app_container",unit,BUNDLE,"data")).resolve(strict=True)
    assert path.parent==(device/"data/Containers/Data/Application").resolve(strict=True)
    uuid.UUID(path.name)
    docs=path/"Documents"
    assert docs.resolve(strict=True)==docs
    end=docs/(token+".end")
    measured=docs/f"due-{token}-1.json"
    assert not measured.exists()
    if observing:
        fd=os.open(end,os.O_WRONLY | os.O_NOFOLLOW)
        with os.fdopen(fd,"wb") as f:
            st=os.fstat(fd)
            assert stat.S_ISREG(st.st_mode) and st.st_nlink==1 and st.st_size==0
            f.write(token.encode())
        deadline=time.monotonic()+60
        while not measured.is_file() and time.monotonic()<deadline:time.sleep(0.05)
        assert measured.resolve(strict=True)==measured
        r=json.loads(measured.read_bytes())
        assert (r["token"],r["device"],r["pid"])==(token,unit,original["pid"])
        assert Path(r["path"]).resolve(strict=True)==Path(original["path"]).resolve(strict=True)
        assert r["faces"] and r["events"]
        shutil.copyfile(measured,out/"measure.json")
    else:
        assert not end.exists()
    assert identity()==original
    write(out/"data.json",dict(unit=unit,data=str(path),observed=observing))

def evidence(unit,raw,result,out):
    body=raw.read_text(errors="replace")
    names=re.findall(r"LOAN SCREEN ([a-z-]+)\s*$",body,re.M)
    def marks(key):
        return [json.loads(x) for x in re.findall("LOAN "+key+" (\\{[^\\n]+\\})$",body,re.M)]
    taps=marks("TAP")
    phones=marks("PHONE")
    write(out/"events.json",dict(screens=names,touches=taps,phones=phones))
    assert len(names)==len(set(names)) and set(names)<=set(STAGES+["stopped"])
    export=raw.parent/"images"
    read("xcrun","xcresulttool","export","attachments","--path",result,"--output-path",export)
    expected={kind+"-"+name for kind in ["Loan","Tree"] for name in names}
    seen={}
    for test in json.loads((export/"manifest.json").read_bytes()):
        for mark in test["attachments"]:
            name=re.sub(r"_\d+_[\w-]{36}(?:\.\w+)?$", "", mark["suggestedHumanReadableName"])
            if name not in expected:continue
            file=mark["exportedFileName"]
            assert name not in seen and mark["deviceId"]==unit
            assert re.fullmatch(r"[A-Fa-f0-9-]+(?:\.\w+)?",file)
            source=export/file
            assert not source.is_symlink()
            if name.startswith("Tree-"):
                detail=json.loads(source.read_bytes())
                assert detail["name"]==name[5:] and detail["items"]
                suffix=".json"
            else:
                with source.open("rb") as f:assert f.read(8)==b"\x89PNG\r\n\x1a\n"
                suffix=".png"
            copy=out/(name+suffix)
            shutil.copyfile(source,copy)
            seen[name]=dict(when=mark["timestamp"],sha256=sha(copy))
    write(out/"screens.json",seen)
    assert seen.keys()==expected,(sorted(seen),sorted(expected))
    return names==STAGES and len(taps)==len(STAGES)-1 and len(phones)==1 and phones[0]["phone"]==unit

def drive(unit,category,app,pin,out,watch):
    out.mkdir()
    scratch=TEMP/"scratch"/out.relative_to(OUT)
    scratch.mkdir(parents=True)
    raw=scratch/"test.log"
    result=scratch/"loans.xcresult"
    token=uuid.uuid4().hex
    launch={"SIMCTL_CHILD_TZ":"Etc/UTC"}
    if watch:
        launch.update(SIMCTL_CHILD_LOANS_TOKEN=token,
                      SIMCTL_CHILD_DYLD_INSERT_LIBRARIES=str(HERE/"observe.dylib"))
    args=["-AppleLanguages","(en)","-AppleLocale","en_US"]
    assert not any(k.startswith("SIMCTL_CHILD_") for k in os.environ)
    write(out/"request.json",dict(unit=unit,category=category,app=pin["uuid"],token=token,
        observed=watch,launch=launch,arguments=args))

    def check(when):
        actual=read(*SIM,"ui",unit,"content_size")
        bundle=Path(read(*SIM,"get_app_container",unit,BUNDLE,"app")).resolve(strict=True)
        files=checked(bundle,pin)
        write(out/(when+".json"),dict(unit=unit,bundle=str(bundle),files=files,category=actual))
        assert category==actual
        return bundle

    logged(out/"install.log",*SIM,"install",unit,app,timeout=180)
    try:
        path=check("before")/"Loans"
        failure=None
        def done(*details):flush(unit,token,out,*details,watch)
        os.environ.update(TEST_RUNNER_ACCOUNT_APP=BUNDLE, TEST_RUNNER_ACCOUNT_SCRIPT="activate;loan "+token)
        with record(unit,scratch,out):
            try:
                with live_app(unit,BUNDLE,path,out,abrupt=False,after_visit=done,
                              arguments=args,launch_environment=launch):
                    logged(raw,*TEST,"-destination","id="+unit,"-resultBundlePath",result,
                           "test-without-building","-only-testing:Observe/Observe/testScript",timeout=1200)
            except Exception as e:
                (out/"during-visit.txt").write_text(traceback.format_exc())
                failure=e
        assert check("after")/"Loans"==path
        if raw.is_file():
            shutil.copyfile(raw.with_suffix(".step.json"),out/"test.json")
            if result.is_dir():
                complete=evidence(unit,raw,result,out)
                if not failure:assert complete,"incomplete visit"
            elif not failure:raise RuntimeError("no XCTest result")
        if failure:raise failure
        assert raw.is_file()
    finally:
        logged(out/"uninstall.log",*SIM,"uninstall",unit,BUNDLE,timeout=180)

def compile_driver():
    logged(OUT/"compile.log",*TEST,"-destination","generic/platform=iOS Simulator","build-for-testing",timeout=600)

def main():
    os_version=os.environ["IOS_VERSION"]
    assert os_version in ("26.5","27.2")
    runtime="com.apple.CoreSimulator.SimRuntime.iOS-"+os_version.replace(".","-")
    options=json.loads(read(*SIM,"list","runtimes","-j"))["runtimes"]
    matching=[x for x in options if x["identifier"]==runtime and x["isAvailable"]
              and "arm64" in x["supportedArchitectures"]]
    build,=set(x["buildversion"] for x in matching)
    pin=json.loads((HERE/"release.json").read_bytes())
    write(OUT/"visit.json",dict(runtime=runtime,build=build,phone=PHONE,runner=read("xcodebuild","-version"),
        pin=pin,recipe=os.environ["GITHUB_SHA"],driver=sha(HERE/"Observe.swift"),meter=sha(HERE/"observe.dylib")))
    app=unpack(TEMP/"unchanged",TEMP/"sealed",pin)
    used={uuid.UUID(d["udid"]) for group in devices().values() for d in group}
    errors={}
    with fresh_phone(OUT/"template",runtime,used) as template:
        logged(OUT/"shutdown.log",*SIM,"shutdown",template,timeout=300)
        for category in ("accessibility-extra-large","large"):
            dest=OUT/category
            with fresh_phone(dest,runtime,used,template) as unit:
                logged(dest/"text.log",*SIM,"ui",unit,"content_size",category,timeout=120)
                for label,observe in [("as-shipped",False),("first-layout",True)]:
                    print(category,label,flush=True)
                    try:drive(unit,category,app,pin["app"],dest/label,observe)
                    except Exception:
                        key=category+"/"+label
                        errors[key]=traceback.format_exc()
                        print(errors[key],flush=True)
    write(OUT/"missed.json",errors)
    if errors:raise SystemExit("Missing "+", ".join(errors))

if __name__=="__main__":main()
