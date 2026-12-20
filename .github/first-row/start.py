"""Use a clone of a phone which has finished its first boot."""
import os, subprocess as sp, time, uuid
from pathlib import Path
import cold
from receipts import logged, write

HERE=Path(__file__).resolve().parent
OUT=Path(os.environ["RUNNER_TEMP"])/"results"/"phones"
MODEL="com.apple.CoreSimulator.SimDeviceType.iPhone-18-Pro"
RUNTIME="com.apple.CoreSimulator.SimRuntime.iOS-27-2"

def main():
    OUT.mkdir()
    cold.PHONE=MODEL
    used={uuid.UUID(d["udid"]) for group in cold.devices().values() for d in group}
    with cold.fresh_phone(OUT/"template",RUNTIME,used) as template:
        logged(OUT/"shutdown.log",*cold.SIM,"shutdown",template,timeout=300)
        with cold.fresh_phone(OUT/"station",RUNTIME,used,template) as sim:
            write(OUT/"before.json",dict(sim=sim,time=time.time(),cpus=os.cpu_count(),load=os.getloadavg()))
            result=sp.run(["bash",HERE/"check.sh"],env=dict(os.environ,EXACT_SIM=sim))
            write(OUT/"after.json",dict(sim=sim,time=time.time(),code=result.returncode,load=os.getloadavg()))
            result.check_returncode()

if __name__=="__main__":main()
