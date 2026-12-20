"""Use each repository test to regenerate its own ledger in a clean checkout."""
from pathlib import Path
from contextlib import contextmanager
import hashlib, json, os, re, shutil, subprocess as sp, sys, time

PINS = {
    "stock": "fbe1bb06fa92f03f7ac157ddaf05d36631901ad5 07e8940cdc0986f2a4857f124841a4d5737a7a3e",
    "defaults": "42bdb920ba5d7181d503732eb973544e0909c098 489773c613c52ec8ce34852fed4791406a323a97",
    "recovery": "4d2353d1688479bbdfc42c203c8eaf60f8274a58 92181bf34fae65cfe8766a525cb5f21841c5d108",
    "both": "931ecdf7872740a83562532a695bd966d4d57fe8 116c1b89939ac3c16709f4fa027065a15e9a7d9d"
}
ORIGINAL = "2397b55c33eb2cefc5267d9db2174c81aa0b9c63"
BY_TOTAL = "b6e2f1332adee35d6da63629ad055e55545e27dd"
MODES = {
    "plain": "",
    "native": "--cfg exact_native",
    "fields": "--cfg exact_native --cfg exact_canvas_field_events",
    "images": "--cfg exact_native --cfg exact_typography --cfg exact_canvas_images",
    "web": "",
}
CENSUS = ("exact-core-plan", "census", "app_and_declared_fixture_plans")
WEB = ("exact-static-web", "events", "events_unchanged_pages_keep_all_main_artifacts")
TEMP = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)


def read(*args):
    return sp.check_output(args, text=True, timeout=180).strip()


def sha(path):
    return hashlib.file_digest(path.open("rb"), "sha256").hexdigest()


def write(path, data):
    with path.open("x") as f:
        json.dump(data, f, indent=2)


def clean(pin):
    assert read("git","log","-1","--format=%H %T")==pin
    assert not read("git","status","--porcelain")


class Trial:
    def __init__(self, revision, series):
        self.pin = PINS[revision]
        self.out = TEMP/"ledger-counts"/revision
        self.out.mkdir()
        self.build = TEMP/("rust-"+revision)
        self.build.mkdir()
        self.env = dict(os.environ, RUSTFLAGS=MODES[series], CARGO_TARGET_DIR=str(self.build))
        assert not any(k in self.env for k in ("EXACT_BLESS","EXACT_ROOT_DEVELOPMENT",
                       "EXACT_CORE_PLAN_CENSUS_OUTPUT","CARGO_ENCODED_RUSTFLAGS"))

    def run(self, step, *args, **env):
        log = self.out/(step+".log")
        start = time.time()
        with log.open("xb") as f:
            rc = sp.run(list(map(str,args)),env=dict(self.env, **env), stdout=f,stderr=sp.STDOUT).returncode
        write(log.with_suffix(".step.json"), dict(args=list(map(str,args)), testFlags=env,
              start=start, end=time.time(), exit=rc, free=shutil.disk_usage(".").free))
        return rc,log.read_text()

    def compile(self, package, target, name):
        read("git","switch","--detach",self.pin.split()[0])
        clean(self.pin)
        assert self.run("install","bun","install","--frozen-lockfile")[0]==0
        rc, log = self.run("compile","cargo","test","--locked","-p",package,"--test",target,
                           "--no-run","--message-format=json")
        assert rc==0, rc
        messages=[json.loads(s) for s in log.splitlines() if s.startswith("{")]
        units=[x for x in messages if x.get("reason")=="compiler-artifact"]
        assert units and all(x["fresh"] is False for x in units)
        binary,=[Path(x["executable"]).resolve() for x in units
                 if x["executable"] and x["target"]["name"]==target]
        assert self.build in binary.parents
        self.binary,self.digest=binary,sha(binary)
        self.args=("cargo","test","--locked","-p",package,"--test",target,"--",name,"--exact","--nocapture")
        write(self.out/"source.json",dict(pin=self.pin,program=sha(binary),compiled=len(units),
                                       flags=self.env["RUSTFLAGS"],name=name))
        clean(self.pin)

    def test(self, step, mismatch, **env):
        rc,log=self.run(step,*self.args,**env)
        assert sha(self.binary)==self.digest
        if rc==0:
            assert "test result: ok. 1 passed; 0 failed; 0 ignored;" in log, step
            return True
        assert rc==101 and "test result: FAILED. 0 passed; 1 failed;" in log and mismatch in log, step
        return False

    def census(self, series):
        self.compile(*CENSUS)
        suffix="" if series=="plain" else "-"+series
        name=f"census{suffix}.tsv"
        ledger=Path("engine/core-plan/tests")/name
        fresh=self.out/name
        differs="census differs at line "
        matches=self.test("before",differs,EXACT_CORE_PLAN_CENSUS_OUTPUT=str(fresh))
        generated=fresh.read_bytes()
        assert matches==(ledger.read_bytes()==generated)
        count,=re.match(rb"apps\t([0-9]+)\n",generated).groups()
        assert int(count)>0 and b"\nplan\t" in generated
        with edit(ledger,generated):
            assert self.test("read-back",differs)
            poison=generated.replace(b"apps\t"+count+b"\n",b"apps\t0\n",1)
            with edit(ledger,poison):
                assert not self.test("wrong-count","census differs at line 1;")
        clean(self.pin)
        if series=="plain":
            self.seed_player()
            clean(self.pin)
        return dict(unchanged=matches,apps=int(count),sha256=sha(fresh))

    def seed_player(self):
        tests=Path("engine/core-plan/tests")
        def source(rev):
            return sp.check_output(["git","show",f"{rev}:{tests}/census/audit.rs"])
        test=Path(__file__).with_name("player.rs")
        code={
            tests/"player_probe.rs":test.read_bytes(),
            tests/"census/original.rs":source(ORIGINAL),
            tests/"census/by_total.rs":source(BY_TOTAL),
        }
        staged={}
        try:
            for path,data in code.items():
                with path.open("xb") as f:
                    f.write(data)
                    staged[path]=data
            rc,log=self.run("player","cargo","test","--locked","--offline","-p","exact-core-plan",
                            "--test","player_probe","--","--nocapture")
            assert rc==0 and "test result: ok. 1 passed; 0 failed; 0 ignored;" in log
            lines=[s for s in log.splitlines() if s.startswith(("Player has","Caught "))]
            assert len(lines)==9
            write(self.out/"player.json",dict(test=sha(test),checks=lines))
        finally:
            for path,data in staged.items():
                assert path.read_bytes()==data
                path.unlink()

    def web(self):
        self.compile(*WEB)
        changed=": publication changed; regenerate on the merged tree:"
        ledger=Path("web/tests/events-baseline")
        notes=ledger/"apps%2Fnotes.json"
        clean(self.pin)
        matches=self.test("before",changed)
        original=self.build/"saved-pages"
        shutil.move(ledger,original)
        try:
            ledger.mkdir()
            assert self.test("record",changed,EXACT_BLESS="1")
            assert self.test("read-back",changed)
            pages=json.loads(notes.read_bytes())
            pages["apps/notes"]["index.html"]="0"*64
            with edit(notes,json.dumps(pages).encode()):
                assert not self.test("wrong-page","apps/notes/index.html"+changed)
            records=inventory(ledger)
            assert matches==(records==inventory(original))
        finally:
            shutil.move(ledger,self.out/"pages")
            shutil.move(original,ledger)
        clean(self.pin)
        return dict(unchanged=matches,pages=records)


def inventory(directory):
    files=list(directory.iterdir())
    assert files and all(p.name.endswith(".json") and p.is_file() and not p.is_symlink() for p in files)
    return {p.name:sha(p) for p in sorted(files)}


@contextmanager
def edit(path, value):
    assert path.is_file() and not path.is_symlink()
    old=path.read_bytes()
    path.write_bytes(value)
    try:
        yield
    finally:
        assert path.read_bytes()==value
        path.write_bytes(old)


if __name__=="__main__":
    series,=sys.argv[1:]
    for rev in PINS:
        case=Trial(rev,series)
        data=case.web() if series=="web" else case.census(series)
        write(case.out/"result.json",data)
        if rev in ("stock", "defaults"):
            assert data["unchanged"], f"{rev} inventory is stale"
