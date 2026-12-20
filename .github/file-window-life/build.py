from pathlib import Path
from subprocess import run, check_output, Popen, TimeoutExpired
import hashlib,json,os,plistlib

base = "d54a3bcaab7cd6da7b2ccc076ab16792098ce591"
def git(*args):
    return check_output(["git", *args]).decode()
recipe = os.environ["GITHUB_SHA"]
assert git("rev-parse", base+"^{tree}").strip() == "47d1abdc5bc64ff52a5c1ab719a95b97d24e740f"
def fixture(path):
    return git("show",recipe+":.github/file-window-life/"+path)
def product(path):
    return git("show",base+":host/macos/"+path)
def prepare(out, probe):
    # Reuse the actual file class through makeWindowControllers. Its app
    # menu serves library sessions, which this fixture does not boot.
    doc,_ = product("swift/Documents.swift").split("\n  static func installCommands()")
    rules = product("swift/WorkspaceRules.swift")
    rules = rules[rules.index("enum MacTextFile {"):].split("\n}",1)[0]+"\n}\n"
    if probe:
        lines = doc.split("\n")
        lines.insert(lines.index("    addWindowController(controller)")+1,
                     '    record("added controller", self)')
        doc = "\n".join(lines) + "\n" + fixture("callbacks.swift")
    else:
        doc += "}\n"
    type_xml = product("src/plist.rs").split('r#"  <key>CFBundleDocumentTypes')[1]
    doc_types = plistlib.loads(("<plist><dict><key>CFBundleDocumentTypes"+
                                type_xml.split('"#')[0]+"</dict></plist>").encode())
    arm = "Calls" if probe else "Original"
    app = out/(arm+".app")
    binary = app/"Contents/MacOS/Visit"
    binary.parent.mkdir(parents=True)
    info = dict(doc_types,CFBundleName=arm,CFBundleDisplayName=arm,
                CFBundleIdentifier="org.exact.test.file.windows."+arm,
                CFBundleExecutable="Visit", CFBundleVersion="1",CFBundlePackageType="APPL",
                NSPrincipalClass="NSApplication",LSUIElement=True)
    plist = app/"Contents/Info.plist"
    plist.write_bytes(plistlib.dumps(info))
    source = out/arm/"main.swift"
    source.parent.mkdir()
    source.write_text(doc+"\n"+rules+"\n"+fixture("visit.swift"))
    for name in ("Solo","Unseen","Left","Right"):
        (source.parent/(name+".txt")).write_text(name+"\n")
    return arm,app,binary,plist,source

def compile(source,binary,app):
    arch = check_output(["uname","-m"],text=True).strip()
    run(["xcrun","swiftc","-O","-swift-version","5","-target",arch+"-apple-macosx14.0",
         source,"-o",binary],check=True,timeout=75)
    run(["/usr/bin/codesign","--sign","-",app],check=True)
    run(["/usr/bin/codesign","--verify","--strict",app],check=True)

def main():
    out = Path(os.environ["RUNNER_TEMP"])
    results = out/"results"
    for probe in (True,False):
        arm,app,binary,plist,source = prepare(out,probe)
        compile(source,binary,app)
        digests = {str(p.relative_to(out)):hashlib.sha256(p.read_bytes()).hexdigest()
                   for p in (source,plist,binary)}
        rev = lambda pin:git("show","-s","--format=%H %T",pin).strip()
        log = results/(arm+".jsonl")
        receipt = dict(kind=arm,inputs=digests,fixture=rev(recipe),product=rev(base))
        (results/(arm+"-identity.json")).write_text(json.dumps(receipt,indent=2))
        with log.open("xb") as f:
            # AppKit treats an unflagged path in argv as a file to open.
            env = dict(os.environ,FILE_WINDOW_VISIT=str(source.parent))
            with Popen([binary],stdout=f,env=env) as process:
                try:
                    assert process.wait(timeout=70)==0
                except TimeoutExpired:
                    trace = source.parent/"stall.txt"
                    run(["/usr/bin/sample",str(process.pid),"1","-file",trace],
                        timeout=7,capture_output=True)
                    if trace.exists():
                        calls = trace.read_text().partition("Call graph:")[2].partition("Binary Images:")[0]
                        (results/(arm+"-calls.txt")).write_text(calls)
                    raise
                finally:
                    if process.poll() is None:
                        process.kill()
        trace = list(map(json.loads,log.read_text().splitlines()))
        assert trace[-1]["step"]=="finished"

if __name__ == "__main__": main()
