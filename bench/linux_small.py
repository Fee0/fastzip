"""Unzipping many small files to disk on Linux, libraries taking turns: python3 linux_small.py [rounds] [sets]

Run it in ~/fastzip-check/bench after building the adapters there. Windows disk times for such files vary up to 10-fold.
"""
import json, pathlib, random, shutil, statistics, subprocess, sys
B = pathlib.Path(__file__).parent.resolve()
W = B / "work"
M = json.loads((B / "corpus/manifest.json").read_text())
CASES = {
    "one": ["fastzip/fastzip[1 thread]", "zip-codec/zip-codec", "eazip/eazip", "ripunzip/ripunzip[single]", "zip/zip"],
    "all": ["fastzip/fastzip", "piz/piz+rayon", "ripzip/ripzip", "eazip/eazip+parallel", "ripunzip/ripunzip", "zip/zip+rayon"],
}
for s in sys.argv[2:] or ("tiny", "source"):
    for threads, cases in CASES.items():
        times = {c: [] for c in cases}
        for _ in range(int(sys.argv[1]) if len(sys.argv) > 1 else 7):
            for c in random.sample(cases, len(cases)):
                shutil.rmtree(W, ignore_errors=True)
                W.mkdir()
                lib, variant = c.split("/", 1)
                p = subprocess.run([B / f"target/release/bench-{lib}", "run", variant, "extract", s, B / "corpus", W], capture_output=True, text=True)
                line = [l for l in p.stdout.splitlines() if l.startswith("@@")]
                if not line:
                    print(f"{s:7} {threads}  {variant} failed: {p.stderr.strip()[-120:]}", flush=True)
                    continue
                r = json.loads(line[0][2:])
                assert r["sum"] == M[s]["sum"], c
                times[c] += r["times"]
        for c, x in sorted(((c, x) for c, x in times.items() if x), key=lambda kv: statistics.median(kv[1])):
            print(f"{s:7} {threads}  {c.split('/', 1)[1]:22} median {1000 * statistics.median(x):7.1f} ms  best {1000 * min(x):7.1f}", flush=True)
shutil.rmtree(W, ignore_errors=True)
