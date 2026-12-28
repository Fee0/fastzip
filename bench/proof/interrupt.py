"""Interrupts running operations at different moments: exit code 5 and nothing half-written may be left."""
import os, pathlib, shutil, signal, subprocess, sys, tempfile, time
from common import CORPUS, FASTZIP, run

def interrupted(*c, after):
    p = subprocess.Popen([str(x) for x in c], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
    time.sleep(after)
    p.send_signal(signal.CTRL_BREAK_EVENT)
    t = time.perf_counter()
    out = p.communicate()[0].decode("utf-8", "replace").strip()
    return p.returncode, out, time.perf_counter() - t

bad = 0
with tempfile.TemporaryDirectory(prefix="fastzip-interrupt-") as tmp:
    tmp = pathlib.Path(tmp)
    zips = {}
    for level, after in ((9, 0.15), (9, 0.6), (9, 1.5)):
        code, out, s = interrupted(FASTZIP, "c", CORPUS / "silesia", "-t", 1, "-l", level, "-o", tmp / "a.zip", after=after)
        left = os.listdir(tmp)
        ok = code == 5 and not left
        bad += not ok
        print("ok  " if ok else "FAIL", f"compress after {after} s: exit {code}, stopped in {s * 1000:.0f} ms, left {left}, {out}")
    sizes = {p.name: p.stat().st_size for p in (CORPUS / "silesia").rglob("*") if p.is_file()}
    for after in (0.05, 0.12, 0.2, 0.3):
        d = tmp / "out"
        code, out, s = interrupted(FASTZIP, "x", CORPUS / "silesia.zip", "-t", 1, "-d", d, after=after)
        left = {p.name: p.stat().st_size for p in d.rglob("*") if p.is_file()} if d.exists() else {}
        ok = (code == 5 or code == 0 and left == sizes) and all(sizes[n] == z for n, z in left.items())
        bad += not ok
        print("ok  " if ok else "FAIL", f"extract after {after} s: exit {code}, stopped in {s * 1000:.0f} ms, {len(left)} complete files kept, {out}")
        shutil.rmtree(d, ignore_errors=True)
sys.exit(bad)
