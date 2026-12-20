"""Export Time Profiler samples that name the app's process."""
from collections import Counter
from datetime import datetime
from pathlib import Path
import re
import subprocess
from xml.etree import ElementTree as ET


def xml(path, *selection):
    command = ["xcrun", "xctrace", "export", "--input", str(path), *selection]
    return ET.fromstring(subprocess.check_output(command, timeout=140, stderr=subprocess.DEVNULL))


def tables(toc, pid):
    out = {"tables": sorted({t.attrib["schema"] for t in toc.iter("table") if "schema" in t.attrib})}
    out["target"] = any(
        t.findtext("pid") == str(pid) or t.get("pid") == str(pid)
        for t in toc.findall(".//target/process"))
    for elem in toc.iter("start-date"):
        try:
            out["start_date"] = datetime.fromisoformat(elem.text.replace("Z", "+00:00")).isoformat()
        except (ValueError, TypeError, AttributeError):
            continue
    return out


def number(s):
    if s and re.fullmatch(r"(?:0[xX][0-9a-fA-F]+|[0-9]+)", s):
        return int(s, 16 if s.startswith(("0x", "0X")) else 10)
    return None


class ListOf:
    def __init__(self):
        self.items = []
        self.ids = {}

    def use(self, key):
        if key not in self.ids:
            self.ids[key] = len(self.items)
            self.items.append(key)
        return self.ids[key]


def samples(root, pid):
    ids = {}
    for e in root.iter():
        if (key := e.get("id")) is not None:
            if key in ids:
                raise ValueError("Ambiguous reference")
            ids[key] = e

    def deref(e):
        if e is not None and (ref := e.get("ref")) is not None:
            found = ids[ref]
            if found.tag != e.tag or "ref" in found.attrib:
                raise ValueError("Unexpected reference")
            return found
        return e

    def child(e, *parts):
        for key in parts:
            if e is None:
                break
            e = deref(e.find(key))
        return e

    def n(e, key):
        scalar = child(e, key)
        return None if scalar is None else number(scalar.text)

    bins, frames, stacks = ListOf(), ListOf(), ListOf()
    counts = Counter()
    shape = {}
    lines = []
    names = {}
    for row in root.iter("row"):
        th = child(row, "thread")
        owners = list(map(deref, row.findall("process")))
        if th is not None:
            owners.extend(map(deref, th.findall("process")))
        for e in [row, th, *owners]:
            if e is not None:
                shape.setdefault(e.tag, set()).update(x.tag for x in e)
        pids = {n(o, "pid") for o in owners}
        if pid in pids and pids != {pid}:
            raise ValueError("Inconsistent process")
        if pids != {pid} or len(row.findall("thread")) != 1 or th is None or not n(th, "tid"):
            counts["unattributed" if not owners or None in pids else "not_selected"] += 1
            continue

        tid = n(th, "tid")
        names.setdefault(tid, set()).add(th.get("fmt") or "")
        tagged = child(row, "tagged-backtrace")
        plain = child(row, "backtrace") if tagged is None else child(tagged, "backtrace")
        nodes = plain if plain is not None else tagged
        stack = []
        if nodes is not None:
            shape.setdefault(nodes.tag, set()).update(x.tag for x in nodes)
            for node in nodes.findall("frame"):
                f = deref(node)
                b = child(f, "binary")
                image = None
                if b is not None:
                    image = bins.use((Path(b.get("name", "")).name,
                                      b.get("UUID", b.get("uuid")), b.get("load-addr")))
                symbol = f.get("name")
                if symbol and "/" in symbol:
                    symbol = None
                stack.append(frames.use((image, f.get("addr"), f.get("offset"), symbol)))
        counts["with_stack" if stack else "no_stack"] += 1
        state = child(row, "thread-state")
        value = (state.get("fmt") or state.text) if state is not None else None
        lines.append((n(row, "sample-time"), tid, n(row, "weight"), stacks.use(tuple(stack)), value))

    return dict(pid=pid, threads={k: sorted(v) for k, v in names.items()},
                counts=dict(counts), columns={k: sorted(v) for k, v in shape.items()},
                images=bins.items, frames=frames.items, stacks=stacks.items, samples=lines)
