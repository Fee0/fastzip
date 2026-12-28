"""fastzip against the best other libraries, alternating between them over several rounds.

  python compare.py [--rounds 5] [--rivals 3] [--ops ...] [--sets ...] [--threads one,all]

File watchers and Defender disturb runs that create many files by seconds at a time. Taking turns
spreads that over all of them. The rivals of each case are its fastest libraries in results.jsonl.
Pooled times are appended to results/compare.jsonl.
"""
import argparse, json, statistics
import run

if __name__ == "__main__":
    a = argparse.ArgumentParser()
    a.add_argument("--rounds", type=int, default=5)
    a.add_argument("--rivals", type=int, default=3)
    a.add_argument("--ops", default="read,write,extract,create")
    a.add_argument("--sets", default=",".join(run.MANIFEST))
    a.add_argument("--threads", default="one,all")
    a = a.parse_args()
    best = {}
    for r in map(json.loads, open(run.OUT)):
        if not r.get("error"):
            best[(r["op"], r["set"], r["mt"], r["variant"])] = r
    out = open(run.B / "results" / "compare.jsonl", "a")
    for op in a.ops.split(","):
        for st in a.sets.split(","):
            for threads in a.threads.split(","):
                mt = threads == "all"
                rows = sorted((r for (o, s, m, _), r in best.items() if (o, s) == (op, st) and m == mt and r["lib"] != "fastzip"), key=lambda r: -r["mbps"])
                cases = [("fastzip", "fastzip" if mt else "fastzip[1 thread]")] + [(r["lib"], r["variant"]) for r in rows[: a.rivals]]
                times, size = {v: [] for _, v in cases}, {}
                for i in range(a.rounds):
                    for lib, v in cases[i % len(cases):] + cases[: i % len(cases)]:
                        exe = run.B / "target" / "release" / f"bench-{lib}.exe"
                        r = run.one(exe, {"variant": v, "mt": mt, "op": op}, st)
                        if r.get("error"):
                            print("  ERROR", v, r["error"])
                            continue
                        times[v] += r["times"]
                        size[v] = r.get("zip_bytes")
                mb = run.MANIFEST[st]["bytes"] / 1e6
                line = {v: {"median": round(mb / statistics.median(t), 1), "best": round(mb / min(t), 1), "n": len(t), "zip_bytes": size.get(v)} for v, t in times.items() if t}
                out.write(json.dumps({"op": op, "set": st, "mt": mt, "mbps": line}) + "\n")
                out.flush()
                ours = line.pop(cases[0][1])
                rival = max((x["median"] for x in line.values()), default=0)
                print(f"{op:8}{st:15}{threads:4}{ours['median']:9.1f} ({ours['best']:.1f})  {ours['median'] / rival if rival else 0:5.2f}x  " + "  ".join(f"{v} {x['median']:.1f} ({x['best']:.1f})" for v, x in line.items()), flush=True)
