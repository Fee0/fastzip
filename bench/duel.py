"""Many paired rounds for cases too noisy to rank otherwise: python duel.py <set> <rounds> [minutes] [pause seconds]

Unzips to disk on all threads. With a pause, the output folder is emptied first and the drive gets time to settle, so that no
library pays for the one before it. Every time is kept in results/duel.jsonl, in running order. Prints fastzip's speed relative to each rival with a 95% bootstrap interval over rounds.
"""
import json, random, shutil, statistics as st, sys, time
import run
CASES = [("fastzip", "fastzip"), ("piz", "piz+rayon"), ("ripzip", "ripzip")]
s, rounds, end = sys.argv[1], int(sys.argv[2]), time.time() + 60 * float(sys.argv[3] if len(sys.argv) > 3 else 60)
pause = float(sys.argv[4]) if len(sys.argv) > 4 else 0
started, data = time.strftime("%Y-%m-%d %H:%M"), []
while len(data) < rounds and time.time() < end:
    r = {}
    for lib, v in random.sample(CASES, len(CASES)):
        if pause:
            shutil.rmtree(run.WORK, ignore_errors=True)
            time.sleep(pause)
        x = run.one(run.B / f"target/release/bench-{lib}.exe", {"variant": v, "mt": True, "op": "extract"}, s)
        if x.get("error"):
            sys.exit(f"{v}: {x['error']}")
        r[v] = x["times"]
    data.append(r)
    with open(run.B / "results/duel.jsonl", "a", newline="\n") as f:
        f.write(json.dumps({"started": started, "set": s, "pause": pause, "times": r}) + "\n")
med = lambda d, v: st.median(t for r in d for t in r[v])
print(f"{s}: {len(data)} rounds, {pause:g} s pause, median ms (best): " + ", ".join(f"{v} {1000 * med(data, v):.0f} ({1000 * min(t for r in data for t in r[v]):.0f})" for _, v in CASES))
for _, v in CASES[1:]:
    b = sorted(med(d, v) / med(d, "fastzip") for d in (random.choices(data, k=len(data)) for _ in range(4000)))
    print(f"  fastzip against {v}: {med(data, v) / med(data, 'fastzip'):.2f}x, 95% interval {b[100]:.2f} to {b[-101]:.2f}")
