"""fastzip against the best other libraries, alternating between them over several rounds.

  python compare.py [--rounds 5] [--rivals 3] [--ops ...] [--sets ...] [--threads one,all] [--against variant,...]

File watchers and Defender disturb runs that create many files by seconds at a time. Taking turns
spreads that over all of them. The rivals of each case are its fastest libraries in results.jsonl.
Pooled times are appended to results/compare.jsonl.
"""
import argparse, json, random, statistics, subprocess
import run

if __name__ == "__main__":
    a = argparse.ArgumentParser()
    a.add_argument("--rounds", type=int, default=5)
    a.add_argument("--rivals", type=int, default=3)
    a.add_argument("--ops", default="read,write,extract,create")
    a.add_argument("--sets", default=",".join(run.MANIFEST))
    a.add_argument("--threads", default="one,all")
    a.add_argument("--against", default="", help="name the rivals, for sets that are not in results.jsonl")
    a.add_argument("--others", action="store_true", help="rivals from others.jsonl plus the best Rust library; writes results/others-compare.jsonl")
    a.add_argument("--no-timestamps", action="store_true", help="leave out fastzip restoring file dates")
    a = a.parse_args()
    best = {}
    for r in map(json.loads, open(run.OUT)):
        if not r.get("error"):
            best[(r["op"], r["set"], r["mt"], r["variant"])] = r
    foreign = {}
    if a.others:
        libs = {c["variant"]: d.name for d in (run.B / "adapters").iterdir() if run.command(d.name)[0].exists() for c in run.cases(d.name)}
        for l in map(json.loads, open(run.B / "results" / "compare.jsonl")):  # Has sets that results.jsonl lacks.
            for v, x in l["mbps"].items():
                best[(l["op"], l["set"], l["mt"], v)] = {"lib": libs[v], "variant": v, "mbps": x["median"]}
        for r in map(json.loads, open(run.OUT.with_name("others.jsonl"))):
            foreign[(r["op"], r["set"], r["mt"], r["variant"])] = r
        foreign = {k: r for k, r in foreign.items() if not r.get("error")}

    def fastest(op, st, mt):
        """The best foreign libraries on this set, or on average if they weren't all measured on it."""
        found = {}
        for (o, s, m, _), r in foreign.items():
            if (o, m) == (op, mt):
                top = max(x["mbps"] for (a, b, c, _), x in foreign.items() if (a, b, c) == (o, s, m))
                found.setdefault((r["lib"], r["variant"]), {})[s] = r["mbps"] / top
        return sorted(found, key=lambda k: -found[k].get(st, statistics.mean(found[k].values())))[: a.rivals]
    named = {}
    if a.against:
        for exe in (run.B / "target" / "release").glob("bench-*.exe"):
            for c in map(json.loads, subprocess.run([exe, "list"], capture_output=True, text=True).stdout.splitlines()):
                if c["variant"] in a.against.split(","):
                    named.setdefault((c["op"], c["mt"]), []).append((exe.stem.removeprefix("bench-"), c["variant"]))
    out = open(run.B / "results" / ("others-compare.jsonl" if a.others else "compare.jsonl"), "a")
    for op in a.ops.split(","):
        for st in a.sets.split(","):
            if not run.measured(st, op):
                continue
            for threads in a.threads.split(","):
                mt = threads == "all"
                rows = sorted((r for (o, s, m, _), r in best.items() if (o, s) == (op, st) and m == mt and r["lib"] != "fastzip"), key=lambda r: -r["mbps"])
                cases = [("fastzip", "fastzip" if mt else "fastzip[1 thread]")] + (named.get((op, mt), []) if a.against else [(r["lib"], r["variant"]) for r in rows[: 1 if a.others else a.rivals]])
                cases += fastest(op, st, mt) if a.others else []
                if a.others and op in ("write", "create"):  # Next to ISA-L, whose archives are larger than ours at the default level.
                    cases.append(("fastzip", "fastzip[level 1]" if mt else "fastzip[1 thread, level 1]"))
                if op == "extract" and not a.no_timestamps:  # No library restores timestamps by default; also measure fastzip doing so.
                    cases.insert(1, ("fastzip", "fastzip[timestamps]" if mt else "fastzip[1 thread, timestamps]"))
                times, size = {v: [] for _, v in cases}, {}
                for i in range(a.rounds):
                    if op == "extract":
                        run.settle()
                    for lib, v in random.sample(cases, len(cases)):
                        r = run.one(lib, {"variant": v, "mt": mt, "op": op}, st)
                        if r.get("error"):
                            print("  ERROR", v, r["error"])
                            continue
                        times[v] += r["times"]
                        size[v] = r.get("zip_bytes")
                mb = run.MANIFEST[st]["bytes"] / 1e6
                line = {v: {"median": round(mb / statistics.median(t), 1), "best": round(mb / min(t), 1), "n": len(t), "times": [round(x, 5) for x in t], "zip_bytes": size.get(v)} for v, t in times.items() if t}
                out.write(json.dumps({"op": op, "set": st, "mt": mt, "mbps": line}) + "\n")
                out.flush()
                ours = line.pop(cases[0][1])
                with_dates = line.pop(cases[1][1], None) if op == "extract" and not a.no_timestamps else None
                rival = max((x["median"] for v, x in line.items() if not v.startswith("fastzip")), default=0)
                print(f"{op:8}{st:15}{threads:4}{ours['median']:9.1f} ({ours['best']:.1f})  {ours['median'] / rival if rival else 0:5.2f}x  " + "  ".join(f"{v} {x['median']:.1f} ({x['best']:.1f})" for v, x in line.items()) + (f"  | with timestamps {with_dates['median']:.1f} ({with_dates['best']:.1f})  {with_dates['median'] / rival:.2f}x" if with_dates and rival else ""), flush=True)
