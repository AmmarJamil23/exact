"""Judge the observed visits without reading metrics from Exact's layout engine."""
from pathlib import Path
from hashlib import sha256
import json,math,sys

COLUMNS=(("save","back","favorite"),("add","mixed"))
LABELS=dict(save="Save",back="Back",favorite="Favorite",add="Add a little",mixed="Save العربية")
ORDER=["initial","edge","back","favorite","add","mixed","save"]

def data(root,name):return json.loads((root/(name+".json")).read_bytes())

def process(root,role,size):
    install,start,last,death,stop,test,seen,shots=[data(root,name) for name in
        ("installed","launch","last-screen","exit","stop-result","test","seen","screens")]
    assert (install["role"],install["category"])==(role,size)
    exe="NativeButtons" if role=="native" else "Buttons"
    assert test["exit"]==0 and not seen["stopped"]
    assert install["folder"]+"/"+exe==start["path"]==last["path"]
    assert start["command"][-2:]==[install["unit"],install["bundle"]]
    assert start["pid"]==last["pid"]==death["pid"] and start["born"]==last["born"]
    assert stop["how"]==death["how"]=="simctl terminate" and (stop["phase"],death["note"])==("replied","NOTE_EXIT")
    assert start["requested"]<=float(start["born"])<=start["first"]<last["last"]<=stop["start"]<=death["end"]<=test["end"]
    assert [f["name"] for f in seen["frames"]]==ORDER and len(shots)==len(ORDER)
    stamp=start["first"]
    for key in ORDER:
        name="Press-"+key
        assert stamp<=shots[name]["when"]<last["last"]
        stamp=shots[name]["when"]
        assert sha256((root/(name+".png")).read_bytes()).hexdigest()==shots[name]["sha256"]
    assert sha256(json.dumps(install["files"],sort_keys=True).encode()).hexdigest()==install["tree"]==install["expected"]
    arrived,left=[data(root,step+".step") for step in ("install","remove")]
    def size_read(phase,earliest,latest):
        saved=data(root,phase+".step")
        assert saved["exit"]==0 and earliest<=saved["start"]<=saved["end"]<=latest
        assert saved["argv"][-3:]==["ui",install["unit"],"content_size"]
        assert (root/(phase+".log")).read_text().strip()==size
    size_read("before",arrived["end"],start["requested"])
    size_read("after",test["end"],left["start"])
    assert arrived["exit"]==0 and arrived["end"]<start["requested"]
    assert left["exit"]==0 and test["end"]<left["start"]
    assert left["argv"][-3:]==["uninstall",install["unit"],install["bundle"]]
    return arrived["start"],left["end"],install["unit"],seen["frames"]

def close(a,b):return math.isclose(a,b,abs_tol=1e-5,rel_tol=0)

def missed_taps(frames,native_height):
    initial=frames[0]
    assert initial["receipt"]=="No taps yet" and not initial["point"]
    presses=0
    missed=[]
    for current in frames:
        assert set(current["buttons"])==set(current["labels"])==set(LABELS) and all(current["labels"].values())
        assert all(math.isfinite(v) for r in current["buttons"].values() for v in r)
        assert all(w>0 and h>0 for x,y,w,h in current["buttons"].values())
    for prior,current in zip(frames,frames[1:]):
        action=current["name"]
        key="save" if action=="edge" else action
        x,y,w,h=prior["buttons"][key]
        px,py=current["point"]
        assert close(px,x+w/2) and close(py,y+(native_height-6 if action=="edge" else h/2))
        got=current["receipt"]
        expected=LABELS[key]+f" · {presses+1}"
        if expected!=got:missed.append(dict(target=action,screen=got))
        if got!=prior["receipt"]:
            presses+=1
            assert got in {v+f" · {presses}" for v in LABELS.values()}
    return missed

def relative_delta(observed,reference):
    def offset(frame,top):
        x,y,w,h=frame
        return x-top[0],y-top[1],w,h
    return {k:[x-y for x,y in zip(offset(observed[k],observed["save"]),offset(v,reference["save"]))]
        for k,v in reference.items()}

def check(root,size):
    visits={}
    stopped=0
    units=set()
    for role in ("native","stock","fixed","stock-copy","fixed-copy"):
        began,end,unit,frames=process(root/size/role,role,size)
        assert stopped<began
        stopped=end
        units.add(unit)
        visits[role]=frames
    assert len(units)==1
    for role in ("stock","fixed"):assert visits[role]==visits[role+"-copy"],role+" and lab copy differ"
    native=data(root/size/"native","control")
    pixel=1/native["scale"]
    reference=native["frames"]
    ax=visits["native"][0]["buttons"]
    native_height=ax["save"][3]
    assert max(abs(a-b) for k,v in reference.items() for a,b in zip(v,ax[k]))<=pixel
    assert all(close(box[2],89.5 if k=="favorite" else 148) for k,box in reference.items())
    app={}
    for role,frames in visits.items():
        assert frames[0]["screen"]==visits["native"][0]["screen"]
        delta=relative_delta(frames[0]["buttons"],reference)
        misses=missed_taps(frames,native_height)
        within=max(abs(v) for box in delta.values() for v in box)<=pixel+1e-5
        app[role]=dict(within_pixel=within,frames=frames[0]["buttons"],relative_errors=delta,
            tap=frames[1]["point"],first_response=frames[1]["receipt"],misses=misses)
    return dict(native=native,app=app)

def verdict(root):
    cases={k:check(root,k) for k in ("accessibility-extra-large","large")}
    large,regular=(c["native"] for c in cases.values())
    assert large["category"]!=regular["category"] and large["body"]>regular["body"]
    return cases

if __name__=="__main__":
    root=Path(sys.argv[1])
    cases=verdict(root)
    with (root/"sizes-and-taps.json").open("x") as out:json.dump(cases,out,indent=2)
    for size,row in cases.items():
        for role in ("native","stock","fixed"):
            r=row["app"][role]
            print(size,role,"matches native frames",r["within_pixel"],"first tap",r["first_response"],flush=True)
    assert all(r["within_pixel"] and not r["misses"] for v in cases.values()
               for name,r in v["app"].items() if name in ("native","fixed","fixed-copy"))
