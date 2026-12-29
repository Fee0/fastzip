"""Runs every built adapter one at a time and appends to results/results.jsonl.

  python run.py [--ops read,write] [--only substring] [--variants a,b] [--sets a,b]

Every result is checked: decompressed content against the corpus fingerprint, and written
archives by re-reading them with Python's zipfile (which verifies each CRC).
"""
import argparse, json, os, pathlib, random, shutil, statistics, subprocess, sys, time, zipfile, zlib

B = pathlib.Path(__file__).parent.resolve()
CORPUS, WORK, OUT = B / "corpus", B / "work", B / "results" / "results.jsonl"
MANIFEST = json.loads((CORPUS / "manifest.json").read_text())
TIMEOUT = 240

def measured(st, op):
    """Some sets are archives without a folder to pack, or that Windows can't unpack faithfully."""
    return op in MANIFEST[st].get("ops", ("read", "write", "extract", "create"))

def check_zip(want):
    n = s = 0
    methods = set()
    with zipfile.ZipFile(WORK / "out.zip") as z:
        for i in z.infolist():
            if i.is_dir():
                continue
            d = z.read(i)
            n, s = n + 1, s + zlib.crc32(d)
            methods.add(i.compress_type)
    ok = s == want["sum"] and n == want["files"] and methods <= {0, 8}
    return None if ok else f"bad archive: files={n} methods={methods}"

def settle():
    """Empties the work folder. Deleting many files makes the drive stall for seconds, so no timed run may follow closely."""
    if WORK.exists():
        shutil.rmtree(WORK)
        time.sleep(30)


def one(exe, c, st):
    if c["op"] == "extract":
        work = WORK / f"extract{time.time_ns()}"
        work.mkdir(parents=True)
        time.sleep(5)
        return measure(exe, c, st, work)
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir()
    return measure(exe, c, st, WORK)


def measure(exe, c, st, work):
    want = MANIFEST[st]
    r = {"lib": exe.stem.removeprefix("bench-"), **c, "set": st}
    try:
        p = subprocess.run([exe, "run", c["variant"], c["op"], st, CORPUS, work], capture_output=True, text=True, errors="replace", timeout=TIMEOUT)
    except subprocess.TimeoutExpired:
        return r | {"error": f"timeout {TIMEOUT}s"}
    line = [l for l in p.stdout.splitlines() if l.startswith("@@")]
    if p.returncode or not line:
        return r | {"error": (p.stderr.strip().splitlines() or [f"exit {p.returncode}"])[-1 if "panicked" not in p.stderr else 0][:300]}
    r |= json.loads(line[0][2:])
    r["median"] = statistics.median(r["times"])
    r["mbps"] = want["bytes"] / 1e6 / r["median"]
    if c["op"] in ("read", "extract"):
        if r["sum"] != want["sum"] or r["bytes"] != want["bytes"]:
            r["error"] = f"wrong output: {r['bytes']} bytes, want {want['bytes']}"
    else:
        try:
            e = check_zip(want)
        except Exception as x:
            e = f"bad archive: {x!r}"
        if e:
            r["error"] = e
    return r

if __name__ == "__main__":
    a = argparse.ArgumentParser()
    a.add_argument("--ops", default="read,write,extract,create")
    a.add_argument("--sets", default=",".join(MANIFEST))
    a.add_argument("--only", default="")
    a.add_argument("--variants", default="", help="exact names, separated by commas")
    a.add_argument("--noisy", action="store_true", help="only multi-threaded cases and those with over 20%% spread so far")
    a.add_argument("--seed", type=int, default=0)
    a = a.parse_args()
    noisy = set()
    if a.noisy:
        for r in map(json.loads, open(OUT)):
            if not r.get("error") and (r["mt"] or (max(r["times"]) - min(r["times"])) / r["median"] > 0.2):
                noisy.add((r["variant"], r["op"], r["set"]))
    jobs = []
    for d in sorted((B / "adapters").iterdir()):
        exe = B / "target" / "release" / f"bench-{d.name}.exe"
        if not exe.exists() or a.only not in d.name:
            continue
        for l in subprocess.run([exe, "list"], capture_output=True, text=True).stdout.splitlines():
            c = json.loads(l)
            if c["op"] in a.ops.split(",") and (not a.variants or c["variant"] in a.variants.split(",")):
                jobs += [(exe, c, s) for s in a.sets.split(",") if measured(s, c["op"]) and (not a.noisy or (c["variant"], c["op"], s) in noisy)]
    random.Random(a.seed).shuffle(jobs)  # spread slow drifts (heat, background load) over all libraries
    with open(OUT, "a") as f:
        for i, j in enumerate(jobs):
            if j[1]["op"] == "extract":
                settle()
            r = one(*j)
            f.write(json.dumps(r) + "\n")
            f.flush()
            print(f"[{i+1}/{len(jobs)}] {r['op']:8}{r['set']:15}{r['variant']:28}", r.get("error") or f"{r['mbps']:8.0f} MB/s", flush=True)
