"""Distinguish a missed tap, a stopped app and a timer following the wrong switch."""
import json,math,sys,uuid
from hashlib import sha256
from pathlib import Path

EVENTS=[("off",False,None,0),("off-later",False,None,3),
        ("on",True,"flip",1),("on-later",True,None,6),
        ("reset-b",True,"resetB",1),("after-b",True,None,3),
        ("reset-a",True,"resetA",1),("off-again",False,"flip",1),("off-at-end",False,None,3)]
ORDER=[e[0] for e in EVENTS]

def data(root,name):return json.loads((root/(name+".json")).read_bytes())

def process(root,role,size):
    install,start,last,death,stop,test,seen,shots=[data(root,name) for name in
        ("installed","launch","last-screen","exit","stop-result","test","seen","screens")]
    assert (install["role"],install["category"])==(role,size)
    exe="Clocks"
    assert seen["steps"]==["activate","column clocks","quit"]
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

def edges(rect):
    x,y,w,h=rect
    assert all(map(math.isfinite,rect)) and w>0 and h>0
    return x-w/2, y-h/2, x+w/2, y+h/2

def on_card(parts,name):
    heading=parts["Clock "+name]["rect"]
    width=parts["reset"+name]["rect"][2]
    number=parts[name]["rect"]
    state=parts[{"A":"On","B":"Off"}[name]]["rect"]
    button=parts["reset"+name]["rect"]
    assert heading[1]<number[1]<state[1]<button[1]
    assert all(abs(x[0]-heading[0])<width/2 for x in [button,number,state])

def observe(frames):
    measures={}
    layout={}
    previous=frames[0]["face"]
    end,beat=frames[0]["first"],0
    for row,(step,on,target,elapsed) in zip(frames,EVENTS,strict=True):
        face=row["face"]
        assert row["name"]==step and previous["screen"]==face["screen"]
        assert end<=row["first"]<row["last"]
        lo,top,hi,bottom=edges(face["screen"])
        parts=face["parts"]
        for part in parts.values():
            a,y,b,z=edges(part["rect"])
            assert lo<=a<b<=hi and top<=y<z<=bottom
        for k in "AB":on_card(parts,k)
        assert edges(parts["resetA"]["rect"])[2]<=edges(parts["resetB"]["rect"])[0]
        if target:
            t=row["tap"]
            assert t["target"]==target and t["center"]==previous["parts"][target]["rect"][:2]
            assert end<=t["sent"]<t["returned"]<=row["first"] and t["beatAfter"]>=beat
        else:assert row.get("tap") is None
        text={k:v["text"] for k,v in parts.items()}
        time,a,b=[int(text[key].rsplit(" ",1)[-1]) for key in ["elapsed","A","B"]]
        assert time>=(t["beatAfter"] if target else beat)+elapsed
        assert a>=0 and b>=0 and b%10==0
        expected={k:k for k in ["Clock A","Clock B","On","Off"]}
        expected.update(elapsed=f"Page ticks {time}",page="Page switch "+("on" if on else "off"),
                        A=str(a),B=str(b),resetA="Reset A", resetB="Reset B",
                        flip="Turn page "+("off" if on else "on"))
        assert text==expected
        measures[step]=(time,a,b)
        layout[step]=dict(screen=face["screen"],parts={
            k:v for k,v in parts.items() if k not in ("A","B","elapsed")})
        previous,end,beat=face,row["last"],time
    return measures,layout

def what_ticked(m):
    def interval(first,last):
        dt,a,b=[j-i for i,j in zip(m[first],m[last])]
        assert min(dt,a,b)>=0
        return dict(page=dt,A=a,B=b)
    dark=interval("off","off-later")
    lit=interval("on","on-later")
    after_b=interval("reset-b","after-b")
    off_again=interval("off-again","off-at-end")
    deltas=[dark,lit,after_b,off_again]
    pattern=["".join(k for k in "AB" if d[k]) for d in deltas]
    # A counter must visibly drop after its own reset, even as page time increases.
    assert m["reset-a"][1]<m["after-b"][1] and m["reset-a"][2]>=m["after-b"][2]
    assert m["reset-b"][1]>=m["on-later"][1]
    if pattern==["","AB","AB",""]:
        assert m["reset-b"][2]<m["on-later"][2] and m["off-later"][1:]==(0,0)
        result="page switch controls both clocks"
    elif pattern==["A"]*4:
        assert all(triple[2]==0 for triple in m.values())
        result="A runs with the switch off, on, and off again; B stays off"
    else:raise ValueError(dict(pattern=pattern,deltas=deltas))
    return dict(result=result,advances=deltas,readings=m)

def check(root):
    runtime,devices,packages=[data(root,k) for k in ("runtime","installed","packages")]
    lab=Path(__file__).with_name("releases.json")
    pins=json.loads(lab.read_bytes())
    assert packages["inputs"]==pins and packages["recipe"]==runtime["revision"]
    assert runtime["commits"]=={k:p["source"] for k,p in pins.items()}
    assert all(d["identifier"]==runtime["os"] and d["buildversion"]==runtime["build"] for d in devices) and devices
    assert not data(root,"problems")
    layout,behavior={},{}
    phone=root/"phone"
    size=(phone/"size.log").read_text().strip()
    last,devices=0,set()
    for role in ("before","after","after-copy","before-copy"):
        folder=phone/role
        start,end,id,frames=process(folder,role,size)
        assert start>last
        devices.add(id)
        running,=data(folder,"on-phone")
        assert uuid.UUID(running["phone"])==uuid.UUID(id) and running["version"]=="27.2.0"
        assert running["system"].endswith("(Build "+runtime["build"]+")")
        assert data(folder,"installed")["files"]==packages["files"][role]
        measurements,layout[role]=observe(frames)
        behavior[role]=what_ticked(measurements)
        last=end
    assert len(devices)==1
    for k in pins:
        lab=k+"-copy"
        assert layout[k]==layout[lab] and behavior[k]["result"]==behavior[lab]["result"]
        assert packages["files"][k]==pins[k]["files"] and packages["files"][lab]==packages["guest"][k]["files"]
    assert behavior["before"]["result"]=="page switch controls both clocks"
    assert behavior["after"]["result"]!=behavior["before"]["result"]
    return behavior

if __name__=="__main__":
    root=Path(sys.argv[1])
    with (root/"who-ticked.json").open("x") as f:json.dump(check(root),f,indent=2)
