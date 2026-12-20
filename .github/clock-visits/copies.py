"""Make lab copies without the assertion expressions Rust embedded in its panic text."""
from hashlib import sha256
import json,struct,subprocess as sp
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

HERE=Path(__file__).resolve().parent
PINS=json.loads((HERE/"releases.json").read_bytes())
digest=lambda b:sha256(b).hexdigest()
sha=lambda p:digest(p.read_bytes())

def release(packs,arm,parent):
    p=PINS[arm]
    def input_file(name):
        file=(packs/name).resolve(strict=True)
        assert file.is_relative_to(packs.resolve())
        return file
    for name,key in p["records"].items():assert sha(input_file(name))==key
    archive=input_file(p["archive_path"])
    assert sha(archive)==p["archive"]
    assert Path(p["app"]).name==p["app"] and p["app"].endswith(".app")
    app=parent/p["app"]
    app.mkdir(parents=True)
    remaining=dict(p["files"])
    with ZipFile(archive) as z:
        for row in z.infolist():
            if row.is_dir():continue
            name=Path(row.filename).relative_to(p["app"])
            assert not name.is_absolute() and ".." not in name.parts
            data=z.read(row)
            assert digest(data)==remaining.pop(str(name))
            (app/name).parent.mkdir(exist_ok=True,parents=True)
            with (app/name).open("xb") as out:out.write(data)
    assert not remaining
    (app/PINS[arm]["executable"]).chmod(0o755)
    return app

def check_content(raw,arm):
    """Check every byte up to the signature, including all load commands and code."""
    pos,cmd,segment=PINS[arm]["unsigned"],PINS[arm]["signature"],PINS[arm]["linkedit"]
    assert struct.unpack_from("<4I",raw,cmd)==(0x1d,16,pos,len(raw)-pos)
    assert raw[segment+8:segment+24].rstrip(b"\0")==b"__LINKEDIT"
    vm,start,n=struct.unpack_from("<3Q",raw,segment+32)
    assert start==PINS[arm]["link_start"] and start+n==len(raw) and n<=vm<=n+0x4000
    body=bytearray(raw[:pos])
    for at,width in [(cmd+12,4),(segment+32,8),(segment+48,8)]:body[at:at+width]=bytes(width)
    assert digest(body)==PINS[arm]["guest_content"]

def omit_source(raw,arm):
    assert digest(raw)==PINS[arm]["files"][PINS[arm]["executable"]]
    result=bytearray(raw)
    for start,n in PINS[arm]["panic_text"]:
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
    exe=app/PINS[arm]["executable"]
    exe.write_bytes(omit_source(exe.read_bytes(),arm))
    sign(app)
    check_content(exe.read_bytes(),arm)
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
    expected=PINS[name]["files"]
    assert files.keys()==expected.keys()
    assert all(files[k]==expected[k] for k in files if k!=PINS[name]["executable"])
    return dict(archive=sha(archive),files=files)
