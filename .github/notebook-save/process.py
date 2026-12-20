"""Keep a kernel exit watch on the process launched by simctl."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from pathlib import Path
from threading import Event
import os, re, select, socket, time, uuid
from cold import SIM
from receipts import read, write


@contextmanager
def live_app(unit, app_id, program, dest):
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

        def last_screen():
            while not stop.is_set():
                try:
                    conn, _ = server.accept()
                except TimeoutError:
                    continue
                with conn, conn.makefile("rb") as incoming:
                    conn.settimeout(10)
                    assert incoming.read(len(stamp)) == stamp.encode()
                    observed = identity()
                    assert original == observed
                    write(dest / "last-screen.json", dict(last=time.time(), **observed))
                    conn.sendall(b"1")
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
        assert job.result(), "the last-screen check never ran"
        event, = queue.control(None, 1, 60)
        assert event.filter == select.KQ_FILTER_PROC and event.ident == pid and event.fflags & select.KQ_NOTE_EXIT
        write(dest / "exit.json", dict(pid=pid, note="NOTE_EXIT", end=time.time()))
