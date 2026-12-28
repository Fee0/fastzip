"""Many paired rounds for cases too noisy to rank otherwise: python duel.py <set> <rounds> [minutes]

Unzips to disk on all threads. Prints fastzip's speed relative to each rival with a 95% bootstrap interval over rounds.
"""
import random, statistics as st, sys, time
import run
CASES = [("fastzip", "fastzip"), ("piz", "piz+rayon"), ("ripzip", "ripzip")]
s, rounds, end = sys.argv[1], int(sys.argv[2]), time.time() + 60 * float(sys.argv[3] if len(sys.argv) > 3 else 60)
data = []
while len(data) < rounds and time.time() < end:
    r = {}
    for lib, v in random.sample(CASES, len(CASES)):
        x = run.one(run.B / f"target/release/bench-{lib}.exe", {"variant": v, "mt": True, "op": "extract"}, s)
        if x.get("error"):
            sys.exit(f"{v}: {x['error']}")
        r[v] = x["times"]
    data.append(r)
med = lambda d, v: st.median(t for r in d for t in r[v])
print(f"{s}: {len(data)} rounds, median ms (best): " + ", ".join(f"{v} {1000 * med(data, v):.0f} ({1000 * min(t for r in data for t in r[v]):.0f})" for _, v in CASES))
for _, v in CASES[1:]:
    b = sorted(med(d, v) / med(d, "fastzip") for d in (random.choices(data, k=len(data)) for _ in range(4000)))
    print(f"  fastzip against {v}: {med(data, v) / med(data, 'fastzip'):.2f}x, 95% interval {b[100]:.2f} to {b[-101]:.2f}")
