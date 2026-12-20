"""Read both clocks on the same iPhone, with installed-tree and process checks."""
import json,os,re,sys,traceback,uuid
import copies
from visit import COMMAND,HERE,TEMP,OUT,drive
from receipts import logged,read,sha,write
from cold import SIM,PHONE,devices,fresh_phone

ROOT=HERE/"apps"

def pack():
    guest=TEMP/"clock-apps"
    guest.mkdir()
    packs=TEMP/"originals"
    files={}
    apps={}
    for key,pin in copies.PINS.items():
        original=copies.release(packs,key,ROOT/key)
        copies.verify(original)
        lab=copies.lab_copy(packs,key,ROOT/(key+"-copy"))
        apps[key]=copies.pack(lab,key,guest)
        files[key],files[key+"-copy"]=pin["files"],apps[key]["files"]
    OUT.mkdir()
    write(OUT/"packages.json",dict(recipe=os.environ["GITHUB_SHA"],
        inputs=copies.PINS,guest=apps,files=files))

def visit():
    logged(OUT/"compile.log",*COMMAND,"-destination","generic/platform=iOS Simulator","build-for-testing",timeout=300)
    runtime="com.apple.CoreSimulator.SimRuntime.iOS-27-2"
    inventory=json.loads(read(*SIM,"list","runtimes","-j"))["runtimes"]
    installed=[r for r in inventory if r["version"]=="27.2" and r["identifier"]==runtime
               and r["isAvailable"] and "arm64" in r["supportedArchitectures"]]
    write(OUT/"installed.json",installed)
    assert installed
    build,=set(r["buildversion"] for r in installed)
    write(OUT/"runtime.json",dict(os=runtime,model=PHONE,build=build,xcode=read("xcodebuild","-version"),
        revision=os.environ["GITHUB_SHA"],driver=sha(HERE/"Observe.swift"),commits={k:copies.PINS[k]["source"] for k in ("before","after")}))
    used={uuid.UUID(d["udid"]) for group in devices().values() for d in group}
    errors={}
    with fresh_phone(OUT/"template",runtime,used) as template:
        logged(OUT/"shutdown.log",*SIM,"shutdown",template,timeout=300)
        sessions=OUT/"phone"
        with fresh_phone(sessions,runtime,used,template) as unit:
            settings=sessions/"size.log"
            logged(settings,*SIM,"ui",unit,"content_size",timeout=180)
            size=settings.read_text().strip()
            assert re.fullmatch(r"[a-z]+(-[a-z]+)*",size)
            for role in ("before","after","after-copy","before-copy"):
                try:
                    app=ROOT/role/"Clocks.app"
                    copies.verify(app)
                    drive(unit,role,app,size,"clocks",sessions/role)
                except Exception as e:
                    errors[role]=dict(kind=type(e).__name__,stack=traceback.format_list(
                        traceback.extract_tb(e.__traceback__)))
                    write(sessions/(role+"-error.json"),errors[role])
    write(OUT/"problems.json",errors)
    assert not errors,list(errors)

if __name__=="__main__":{"pack":pack,"visit":visit}[sys.argv[1]]()
