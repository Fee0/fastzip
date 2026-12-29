"""Compares whole programs, start-up included: fastzip, Zipflare and 7-Zip, taking turns.

  python tools.py <zipflare.exe> [rounds] [sets]
"""
import json, pathlib, random, shutil, statistics, subprocess, sys, time

B = pathlib.Path(__file__).parent.resolve()
C, W = B / "corpus", B / "work"
FAST, FLARE, SEVEN = B.parent / "target/release/fastzip.exe", sys.argv[1], "C:/Program Files/7-Zip/7z.exe"
M = json.loads((C / "manifest.json").read_text())
ZIP = {
    "fastzip": lambda s, z: [FAST, "c", s, "-o", z],
    "Zipflare": lambda s, z: [FLARE, "compress", s, "-o", z],
    "7-Zip -mx1": lambda s, z: [SEVEN, "a", "-tzip", "-mx1", "-bd", z, s],
}
UNZIP = {
    "fastzip": lambda z, d: [FAST, "x", z, "-d", d],
    "Zipflare": lambda z, d: [FLARE, "extract", z, "-d", d],
    "7-Zip": lambda z, d: [SEVEN, "x", "-bd", z, f"-o{d}"],
}

def timed(c):
    t = time.perf_counter()
    subprocess.run([str(x) for x in c], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return time.perf_counter() - t

def size(d):
    return sum(p.stat().st_size for p in d.rglob("*") if p.is_file())

rounds = int(sys.argv[2]) if len(sys.argv) > 2 else 5
out = open(B / "results/tools.jsonl", "a")
for s in sys.argv[3].split(",") if len(sys.argv) > 3 else [s for s in M if "ops" not in M[s]]:
    shutil.rmtree(W, ignore_errors=True)
    W.mkdir()
    mb, times, sizes = M[s]["bytes"] / 1e6, {}, {}
    for i in range(rounds):
        order = random.sample(list(ZIP), len(ZIP))  # With a fixed order, results depended on which program ran before.
        for t in order:
            z = W / f"{t}.zip"
            z.unlink(missing_ok=True)
            times.setdefault(("zip", t), []).append(timed(ZIP[t](C / s, z)))
            sizes[t] = z.stat().st_size
        for t in order:
            for kind, z in (("unzip own", W / f"{t}.zip"), ("unzip foreign", C / f"{s}.zip")):
                d = W / "out"
                times.setdefault((kind, t), []).append(timed(UNZIP[t.split(" -")[0]](z, d)))
                assert size(d) == M[s]["bytes"], (t, kind)
                shutil.rmtree(d)
    r = {f"{k}|{t}": round(mb / statistics.median(v), 1) for (k, t), v in times.items()}
    out.write(json.dumps({"set": s, "mbps": r, "zip_bytes": sizes}) + "\n")
    out.flush()
    for k in ("zip", "unzip own", "unzip foreign"):
        print(f"{s:15}{k:14}" + "".join(f"{t.split(' -')[0]:>10}{r[f'{k}|{t}']:8.1f}" for t in ZIP), flush=True)
    print(f"{'':15}{'size in MB':14}" + "".join(f"{'':10}{sizes[t] / 1e6:8.2f}" for t in ZIP), flush=True)
shutil.rmtree(W)
