"""Keep build progress if the runner disconnects before artifact upload."""
from pathlib import Path
import json
import resource
import shutil
import subprocess
import sys
import time


def watch(log, args, every=60):
    start = time.monotonic()
    log.parent.mkdir(parents=True, exist_ok=True)
    with log.open("x") as file:
        def sample(state, code=None):
            stats = {}
            if shutil.which("vm_stat"):
                try:
                    stats["host_vm"] = subprocess.check_output(["vm_stat"], text=True, timeout=5)
                except (subprocess.SubprocessError, OSError) as error:
                    stats["missing_vm_sample"] = str(error)
            disk = shutil.disk_usage(log.parent)
            print(f"{state} at {round(time.monotonic()-start)} s, {disk.free//(1024**2)} MiB free", flush=True)
            json.dump(dict(seconds=time.monotonic()-start, free_bytes=disk.free, state=state, code=code,
                           child_max_rss=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss, **stats), file)
            file.write("\n")
            file.flush()

        sample("start")
        with subprocess.Popen(args) as build:
            while True:
                try:
                    code = build.wait(timeout=every)
                    break
                except subprocess.TimeoutExpired:
                    sample("building")
        sample("end", code)
    return code


if __name__ == "__main__":
    sys.exit(watch(Path(sys.argv[1]), sys.argv[2:]))
