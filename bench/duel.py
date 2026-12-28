"""Many paired rounds for cases too noisy to rank otherwise: python duel.py <set> <rounds> [minutes] [library:variant,...]

Unzips to disk, on all threads against piz and ripzip unless other libraries are named; fastzip comes first. Every time is kept in results/duel.jsonl, in running order.
Prints the share of stalled runs, over twice the library's best time, and fastzip's speed relative to each rival with a 95% bootstrap interval over rounds.
"""
import json, random, statistics as st, sys, time
import run
CASES = [c.split(":") for c in (sys.argv[4] if len(sys.argv) > 4 else "fastzip:fastzip,piz:piz+rayon,ripzip:ripzip").split(",")]
s, rounds, end = sys.argv[1], int(sys.argv[2]), time.time() + 60 * float(sys.argv[3] if len(sys.argv) > 3 else 60)
started, data = time.strftime("%Y-%m-%d %H:%M"), []
while len(data) < rounds and time.time() < end:
    run.settle()
    r = {}
    for lib, v in random.sample(CASES, len(CASES)):
        x = run.one(run.B / f"target/release/bench-{lib}.exe", {"variant": v, "mt": True, "op": "extract"}, s)
        if x.get("error"):
            sys.exit(f"{v}: {x['error']}")
        r[v] = x["times"]
    data.append(r)
    with open(run.B / "results/duel.jsonl", "a", newline="\n") as f:
        f.write(json.dumps({"started": started, "set": s, "method": "settled", "times": r}) + "\n")
OURS = CASES[0][1]
med = lambda d, v: st.median(t for r in d for t in r[v])
print(f"{s}: {len(data)} rounds, median ms (best): " + ", ".join(f"{v} {1000 * med(data, v):.0f} ({1000 * min(t for r in data for t in r[v]):.0f})" for _, v in CASES))
for _, v in CASES:
    t = [x for r in data for x in r[v]]
    print(f"  {v}: {sum(x > 2 * min(t) for x in t)} of {len(t)} runs stalled, mean {1000 * st.mean(t):.0f} ms")
for _, v in CASES[1:]:
    b = sorted(med(d, v) / med(d, OURS) for d in (random.choices(data, k=len(data)) for _ in range(4000)))
    print(f"  fastzip against {v}: {med(data, v) / med(data, OURS):.2f}x, 95% interval {b[100]:.2f} to {b[-101]:.2f}")
