"""Build full PC beta from production UI and service code in a clean staging tree."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import zipfile

root = Path(__file__).resolve().parents[2]
os.chdir(root)
base = root / ".runtime/parity"
stage = base / "src"
stage.mkdir(parents=True, exist_ok=True)
for f in ("main.py","updater.py","favicon.ico","gf2gacha_XKL.spec","tools/UpdateLauncher.cs","backend/desktop_records.py"):
    dst = stage / f
    dst.parent.mkdir(exist_ok=True)
    shutil.copy2(f, dst)
for name in subprocess.check_output(["git","ls-files","backend","json","tools/pyinstaller"],text=True).splitlines():
    if Path(name).is_file() and Path(name).suffix in {".py",".json",".proto",".pyi"}:
        (stage/name).parent.mkdir(exist_ok=True,parents=True)
        shutil.copy2(name,stage/name)
version = json.loads(Path("version.json").read_text("utf8"))
version["current_version"] = "2.0.0-beta.2"
(stage/"version.json").write_text(json.dumps(version),encoding="utf8")
run = lambda *cmd: subprocess.run(cmd,check=True)
run("rustc","--test","prototypes/pc-rust/merge.rs","-o",base/"merge_test.exe")
run(base/"merge_test.exe")
run("rustc","--crate-type=cdylib","-Copt-level=3","-Cstrip=symbols","-Cpanic=abort","prototypes/pc-rust/merge.rs","-o",base/"xkl_merge.dll")
run("node","prototypes/pc-rust/parity.mjs",stage)
os.chdir(stage)
subprocess.run([sys.executable,"-m","PyInstaller","--noconfirm","gf2gacha_XKL.spec"],check=True)
app=stage/"dist/gf2gacha_XKL"
internal=app/"_internal"
shutil.copy2(base/"xkl_merge.dll",internal)
for name in ("certs","records","logs","localdata","cache"):
    assert not (internal/name).exists()
assert (internal/"version.json").read_bytes()==(stage/"version.json").read_bytes()
assert (app/"updater.exe").exists()
with zipfile.ZipFile(base/"beta2.zip","w",zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for f in app.rglob("*"):
        if f.is_file():
            z.write(f,f.relative_to(app.parent))
print("PASS package", (base/"beta2.zip").stat().st_size)
