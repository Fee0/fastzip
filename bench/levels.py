"""Speed and size at the fastest, default and smallest level, for whole programs taking turns.

  python levels.py <zipflare.exe> [rounds]
"""
import json, pathlib, shutil, statistics, subprocess, sys, time
B = pathlib.Path(__file__).parent.resolve()
C, W = B / "corpus", B / "work"
M = json.loads((C / "manifest.json").read_text())
FAST, FLARE, SEVEN = B.parent / "target/release/fastzip.exe", sys.argv[1], "C:/Program Files/7-Zip/7z.exe"
CASES = {f"fastzip -l {n}": lambda s, z, n=n: [FAST, "c", s, "-o", z, "-l", n] for n in (1, 7, 9)}
CASES |= {f"Zipflare {n}": lambda s, z, n=n: [FLARE, "compress", s, "-o", z, "--level", n] for n in (1, 6, 9)}
CASES |= {f"7-Zip -mx{n}": lambda s, z, n=n: [SEVEN, "a", "-tzip", f"-mx{n}", "-bd", z, s] for n in (1,)}
shutil.rmtree(W, ignore_errors=True)
W.mkdir()
z = W / "t.zip"
for s in ("silesia", "source"):
    t, size = {c: [] for c in CASES}, {}
    for i in range(int(sys.argv[2]) if len(sys.argv) > 2 else 3):
        for c, f in CASES.items():
            z.unlink(missing_ok=True)
            b = time.perf_counter()
            subprocess.run([str(x) for x in f(C / s, z)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            t[c].append(time.perf_counter() - b)
            size[c] = z.stat().st_size
    for c in CASES:
        print(f"{s:10}{c:14}{M[s]['bytes'] / 1e6 / statistics.median(t[c]):8.0f} MB/s {100 * size[c] / M[s]['bytes']:6.2f} %", flush=True)
shutil.rmtree(W)
