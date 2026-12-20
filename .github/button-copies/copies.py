"""Make lab copies without the assertion expressions Rust embedded in its panic text."""
from hashlib import sha256
import json,os,plistlib,struct,subprocess as sp
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

HERE=Path(__file__).resolve().parent
PINS=json.loads((HERE/"releases.json").read_bytes())
FMT=PINS["common"]
digest=lambda b:sha256(b).hexdigest()
sha=lambda p:digest(p.read_bytes())

def release(packs,arm,parent):
    p=PINS[arm]
    record=json.loads((packs/arm/"source.json").read_bytes())
    assert record["pin"].split()[0]==p["source"]
    archive=packs/arm/"actions/Buttons.zip"
    assert sha(archive)==p["archive"]
    app=parent/"Buttons.app"
    app.mkdir(parents=True)
    remaining=dict(p["files"])
    with ZipFile(archive) as z:
        for row in z.infolist():
            if row.is_dir():continue
            name=Path(row.filename).relative_to("Buttons.app")
            assert not name.is_absolute() and ".." not in name.parts
            data=z.read(row)
            assert digest(data)==remaining.pop(str(name))
            (app/name).parent.mkdir(exist_ok=True,parents=True)
            with (app/name).open("xb") as out:out.write(data)
    assert not remaining
    (app/"Buttons").chmod(0o755)
    return app

def check_content(raw,arm):
    """Check every byte up to the signature, including all load commands and code."""
    pos,cmd,segment=FMT["unsigned"],FMT["signature"],FMT["linkedit"]
    assert struct.unpack_from("<4I",raw,cmd)==(0x1d,16,pos,len(raw)-pos)
    assert raw[segment+8:segment+24].rstrip(b"\0")==b"__LINKEDIT"
    vm,start,n=struct.unpack_from("<3Q",raw,segment+32)
    assert start==FMT["link_start"] and start+n==len(raw) and n<=vm<=n+0x4000
    body=bytearray(raw[:pos])
    for at,width in [(cmd+12,4),(segment+32,8),(segment+48,8)]:body[at:at+width]=bytes(width)
    assert digest(body)==PINS[arm]["guest_content"]

def omit_source(raw,arm):
    assert digest(raw)==PINS[arm]["files"]["Buttons"]
    result=bytearray(raw)
    for start,n in FMT["panic_text"]:
        assert result[start-18:start]==b"assertion failed: "
        result[start:start+n]=b"?"*n
    check_content(result,arm)
    return result

def verify(app):
    sp.run(["codesign","--verify","--strict",app],check=True)

def sign(app):
    sp.run(["codesign","--force","--sign","-",app],check=True)
    verify(app)

def lab_copy(packs,arm,parent):
    app=release(packs,arm,parent)
    verify(app)
    exe=app/"Buttons"
    exe.write_bytes(omit_source(exe.read_bytes(),arm))
    sign(app)
    check_content(exe.read_bytes(),arm)
    return app

def native(reference_plist,out):
    name="NativeButtons"
    app=out/(name+".app")
    app.mkdir()
    info=plistlib.loads(reference_plist)
    for k in ("CFBundleURLTypes","NSAppTransportSecurity"):del info[k]
    info.update(CFBundleName=name,CFBundleExecutable=name,CFBundleIdentifier="org.example.nativebuttons")
    scenes=info["UIApplicationSceneManifest"]["UISceneConfigurations"]
    scene,=scenes["UIWindowSceneSessionRoleApplication"]
    scene["UISceneConfigurationName"]=name
    scene["UISceneDelegateClassName"]=name+".SceneDelegate"
    (app/"Info.plist").write_bytes(plistlib.dumps(info))
    sp.run(["xcrun","--sdk","iphonesimulator","swiftc","-O","-parse-as-library",
        "-target","arm64-apple-ios26.0-simulator","-module-name",name,
        HERE/"NativeButtons.swift","-o",app/name],check=True)
    sign(app)
    assert sp.check_output(["xcrun","lipo","-archs",app/name]).strip()==b"arm64"
    return app

def pack(app,name,out):
    assert not any(p.is_symlink() for p in app.rglob("*"))
    archive=out/(name+".zip")
    files={}
    with ZipFile(archive,"x",compression=ZIP_DEFLATED) as z:
        for p in sorted(app.rglob("*")):
            if p.is_file():
                files[str(p.relative_to(app))]=sha(p)
                z.write(p,str(p.relative_to(app.parent)))
    expected={"Info.plist","_CodeSignature/CodeResources",app.stem}
    if name!="native":
        expected.add("hello.plan")
        for file in expected-{"Buttons"}:assert PINS[name]["files"][file]==files[file]
    assert expected==set(files)
    return dict(archive=sha(archive),files=files)

def main():
    base=Path(os.environ["RUNNER_TEMP"])
    d=base/"stage"
    d.mkdir()
    apps={arm:lab_copy(base/"packs",arm,d/arm) for arm in ("stock","fixed")}
    apps["native"]=native((apps["stock"]/"Info.plist").read_bytes(),d)
    out=base/"bundles"
    out.mkdir()
    report=dict(inputs=PINS,packages={k:pack(app,k,out) for k,app in apps.items()},
        oracle=sha(HERE/"NativeButtons.swift"),xcode=sp.check_output(["xcodebuild","-version"]).decode(),
        recipe=os.environ["GITHUB_SHA"])
    (base/"bundles.json").write_text(json.dumps(report,indent=2))

if __name__=="__main__":main()
