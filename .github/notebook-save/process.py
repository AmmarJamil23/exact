"""Keep a kernel exit watch on the process launched by simctl."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from pathlib import Path
from threading import Event
import os, plistlib, re, select, signal, socket, time, uuid
from cold import SIM
from receipts import logged, read, write


def match_install(device, bundle, app_id, program, *, abrupt):
    if abrupt:
        assert app_id in ("org.exact.skeleton.notebook-origin.release", "org.exact.skeleton.account-origin.release")
        assert program.suffix == "" and program.name in ("Notes", "Notebook") and program.parent.suffix == ".app"
    installs = device.resolve(strict=True) / "data/Containers/Bundle/Application"
    assert bundle == bundle.resolve(strict=True) and installs in bundle.parents and bundle.suffix == ".app"
    assert program.is_file() and program.resolve(strict=True) == program and program.parent == bundle
    info = plistlib.loads((bundle / "Info.plist").read_bytes())
    assert info["CFBundleExecutable"] == program.name and info["CFBundleIdentifier"] == app_id


@contextmanager
def live_app(unit, app_id, program, dest, *, abrupt):
    device = Path.home()/"Library/Developer/CoreSimulator/Devices"/str(uuid.UUID(unit)).upper()
    bundle = Path(read(*SIM, "get_app_container", unit, app_id, "app")).resolve(strict=True)
    match_install(device, bundle, app_id, program, abrupt=abrupt)
    caller = [*SIM, "launch", unit, app_id]
    requested = time.time()
    output = read(*caller)
    pid = int(re.fullmatch(re.escape(app_id) + r": ([0-9]+)", output)[1])
    assert pid > 1
    first = time.time()
    with closing(select.kqueue()) as queue, socket.socket() as server, ThreadPoolExecutor(1) as pool:
        watch = select.kevent(pid, filter=select.KQ_FILTER_PROC,
                              flags=select.KQ_EV_ADD, fflags=select.KQ_NOTE_EXIT)
        assert not queue.control([watch], 1, 0)

        def identity():
            path = read(Path(__file__).with_name("inspect_note_pid"), str(pid))
            born, exe = path.split("\n")
            assert re.fullmatch(r"\d+\.\d{6}", born) and Path(exe).resolve(strict=True) == program
            assert not queue.control(None, 1, 0), "the app exited before the last step"
            return dict(pid=pid, born=born, path=exe)

        original = identity()
        assert requested <= float(original["born"]) <= first, "the app was already running"
        write(dest / "launch.json", dict(command=caller, requested=requested, first=first, **original))

        # The test contacts this host from the last screen, before XCTest quits the app.
        stamp = uuid.uuid4().hex
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        server.settimeout(1)
        stop = Event()

        state = {"phase": "awaiting last screen"}

        def last_screen():
            while not stop.is_set():
                try:
                    conn, _ = server.accept()
                except TimeoutError:
                    continue
                with conn, conn.makefile("rb") as incoming:
                    conn.settimeout(10)
                    assert incoming.read(len(stamp)) == stamp.encode()
                    state.update(phase="reading process")
                    observed = identity()
                    assert original == observed
                    write(dest / "last-screen.json", dict(last=time.time(), **observed))
                    how = "SIGKILL at the unsaved edit" if abrupt else "simctl terminate"
                    state.update(phase="stopping", how=how, start=time.time())
                    if abrupt:
                        assert identity() == original
                        os.kill(pid, signal.SIGKILL)
                    else:
                        logged(dest/"stop.log", *SIM, "terminate", unit, app_id, timeout=180)
                    state.update(phase="waiting for exit")
                    event, = queue.control(None, 1, 30)
                    assert event.filter == select.KQ_FILTER_PROC and event.ident == pid and event.fflags & select.KQ_NOTE_EXIT
                    write(dest/"exit.json", dict(pid=pid, how=how, note="NOTE_EXIT", end=time.time()))
                    state.update(phase="exited")
                    conn.sendall(b"1")
                    state.update(phase="replied")
                return True
            return False

        job = pool.submit(last_screen)
        env = dict(TEST_RUNNER_LAST_PORT=str(server.getsockname()[1]), TEST_RUNNER_LAST_SCREEN=stamp)
        old = {k:v for k,v in os.environ.items() if k in env}
        os.environ.update(env)
        try:
            yield
        finally:
            for k in env:
                del os.environ[k]
            os.environ.update(old)
            stop.set()
            try:
                done = job.result()
            except Exception as error:
                state.update(fault=type(error).__name__)
                raise
            finally:
                write(dest/"stop-result.json", state)
        assert done, "the last-screen check never ran"
