"""Install only the extra AppKit test and its fixture in a clean CI checkout."""
from pathlib import Path
from shutil import copyfile

source = Path(__file__).resolve().parent
tests = Path("host/macos/tests")
fixture = tests / "window_check"
fixture.mkdir(exist_ok=True)
for name in ["check.rs", "window-matrix.contract", "window-matrix.json", "WindowMatrix.swift"]:
    copyfile(source / name, fixture / name)
runner = tests / "appkit_hardware.rs"
text = runner.read_text()
marker = "let fixture = if live {"
log = "    if !result.status.success() || (name =="
assert text.count(log) == 1
text = text.replace(log, """    for message in stderr.lines().filter(|m| m.contains("Checking ")) {
        eprintln!("{message}");
    }
""" + log)
assert text.count(marker) == 1
runner.write_text(text.replace(marker, '''let fixture = if name == "WindowChecks" {
        matrix_start(&source)
    } else if live {''') + '\ninclude!("window_check/check.rs");\n')
