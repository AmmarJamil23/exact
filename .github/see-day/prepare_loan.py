"""Add Loans steps without changing the test project or the release app."""
from pathlib import Path
from setup import prepare
HERE = Path(__file__).resolve().parent

def extend(file,old,new):
    path=HERE/file
    body=path.read_text()
    assert body.count(old)==1,old
    path.write_text(body.replace(old,new))

def main():
    prepare()
    clause="default: done = try savedStep(app, verb, rest)"
    extend("Observe.swift",clause,'case "loan": done = try visitLoans(app, rest)\n      '+clause)
    with (HERE/"Observe.swift").open("a") as f:
        for p in ["LoanDay.swift","Borrow.swift"]:
            f.write("\n"+(HERE/p).read_text())
    signature="def live_app(unit, app_id, program, dest, *, abrupt"
    extend("process.py",signature,signature+", arguments, launch_environment, after_visit")
    extend("process.py",'unit, app_id]', 'unit, app_id, *arguments]')
    extend("process.py","    output = read(*caller)",
        """    import subprocess as sp
    env=dict(os.environ,**launch_environment)
    output=sp.check_output(caller,env=env,timeout=300).decode().strip()""")
    line='                    how = "SIGKILL'
    extend("process.py",line,'                    after_visit(device, observed, identity)\n'+line)

if __name__=="__main__":main()
