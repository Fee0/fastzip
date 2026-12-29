"""fastzip and its rivals on fewer cores, as on smaller computers: python cores.py [rounds] [sets] [ops]

Windows only. The process may use only some logical processors, and every program is told to start that many threads.
"unaware" is fastzip starting 16 threads all the same, which it did on Windows before it asked for the allowed processors itself.
Every time is appended to results/cores.jsonl. Fewer busy cores may clock higher, so small counts look a little better than on a real small computer.
"""
import ctypes, ctypes.wintypes as w, json, os, random, statistics, sys, time
import run

# On this computer the logical processors 2n and 2n+1 share a core. (cores, threads): which ones may be used
LIMITS = {(c, t): sum(1 << i for i in ([2 * k for k in range(c)] if t == c else range(t))) for c, t in [(1, 1), (2, 2), (2, 4), (4, 4), (4, 8), (6, 12), (8, 8), (8, 16)]}
UNAWARE = [(1, 1), (2, 4), (4, 4), (4, 8)]
RIVAL = {("extract", s): ("ripzip", "ripzip") for s in run.MANIFEST} | {("create", s): ("zip-zlibng", "zip[zlib-ng]+rayon") for s in run.MANIFEST}

K = ctypes.windll.kernel32
K.GetCurrentProcess.restype = w.HANDLE
K.SetProcessAffinityMask.argtypes = [w.HANDLE, ctypes.c_size_t]

def measure(who, limit, op, st):
    lib, variant = ("fastzip", "fastzip") if who != "rival" else RIVAL[op, st]
    threads = 16 if who == "unaware" else limit[1]
    os.environ["FASTZIP_THREADS"] = os.environ["RAYON_NUM_THREADS"] = str(threads)
    assert K.SetProcessAffinityMask(K.GetCurrentProcess(), LIMITS[limit])  # Child processes inherit it.
    try:
        return run.one(run.B / f"target/release/bench-{lib}.exe", {"variant": variant, "mt": True, "op": op}, st)
    finally:
        K.SetProcessAffinityMask(K.GetCurrentProcess(), LIMITS[8, 16])

if __name__ == "__main__":
    rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 3
    sets = (sys.argv[2] if len(sys.argv) > 2 else "mixed,database,source").split(",")
    started = time.strftime("%Y-%m-%d %H:%M")
    for op in (sys.argv[3] if len(sys.argv) > 3 else "extract,create").split(","):
        for st in sets:
            cases = [("fastzip", l) for l in LIMITS] + [("unaware", l) for l in UNAWARE] + [("rival", l) for l in [(1, 1), (2, 4), (4, 8), (8, 16)]]
            times = {c: [] for c in cases}
            for _ in range(rounds):
                if op == "extract":
                    run.settle()
                for who, limit in random.sample(cases, len(cases)):
                    r = measure(who, limit, op, st)
                    if r.get("error"):
                        print("  ERROR", who, limit, r["error"], flush=True)
                        continue
                    times[who, limit] += r["times"]
                    with open(run.B / "results/cores.jsonl", "a", newline="\n") as f:
                        f.write(json.dumps({"started": started, "op": op, "set": st, "who": who, "lib": r["variant"], "cores": limit[0], "threads": limit[1], "times": r["times"]}) + "\n")
            mb = run.MANIFEST[st]["bytes"] / 1e6
            for who in ("fastzip", "unaware", "rival"):
                print(f"{op:8}{st:10}{who:9}" + "".join(f"  {c}c/{t}t {mb / statistics.median(x):6.0f}" for (n, (c, t)), x in times.items() if n == who and x), flush=True)
