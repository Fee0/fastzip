"""Builds of fastzip against each other, unzipping large files to disk: python versions.py <folder with big.zip> <rounds> <old.exe> <new.exe>...

Set CASES and THREADS (comma separated) to run fewer.

`big.zip` comes from spikes/parallel-inflate/make_big.py. Archives named "own" are packed by the first build, so they have an index.
All runs of a round are in random order, each into a new folder. Prints medians and the speed against the first build with a 95% bootstrap interval over rounds.
"""
import os, pathlib, random, shutil, statistics as st, subprocess, sys, time, zipfile
B = pathlib.Path(__file__).resolve().parent
T, rounds, exes = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2]), [pathlib.Path(x).resolve() for x in sys.argv[3:]]
WORK = B / "work/versions"
WORK.mkdir(parents=True, exist_ok=True)
call = lambda *a: subprocess.run([str(x) for x in a], check=True, stdout=subprocess.DEVNULL)
if not (T / "big.tar").exists():
    shutil.unpack_archive(T / "big.zip", T)
four = T / "four"
if not four.exists():
    four.mkdir()
    for i in range(4):
        shutil.copy(B / "corpus/enwik8/enwik8", four / f"copy {i}")
sets = {"own four enwik8": four, "own big.tar": T / "big.tar", "own enwik8": B / "corpus/enwik8", "own silesia": B / "corpus/silesia"}
archives = {}
for name, source in sets.items():
    archives[name] = T / (name.replace(" ", "-") + ".zip")
    if not archives[name].exists():
        call(exes[0], "compress", source, "-o", archives[name])
for name, source in {"big.tar": T / "big.tar", "enwik8": B / "corpus/enwik8/enwik8"}.items():
    archives[f"stored {name}"] = T / f"stored-{name}.zip"
    if not archives[f"stored {name}"].exists():
        with zipfile.ZipFile(archives[f"stored {name}"], "w") as z:
            z.write(source, name)
archives["stored four enwik8"] = T / "stored-four.zip"
if not archives["stored four enwik8"].exists():
    with zipfile.ZipFile(archives["stored four enwik8"], "w") as z:
        for p in sorted(four.iterdir()):
            z.write(p, p.name)
archives |= {"foreign incompressible": B / "corpus/incompressible.zip", "foreign enwik8": B / "corpus/enwik8.zip"}
archives = {a: p for a, p in archives.items() if a in os.environ.get("CASES", a).split(",")}
THREADS = [int(t) for t in os.environ.get("THREADS", "1,4,8,16").split(",")]
content = lambda d: {p.relative_to(d): p.read_bytes() for p in d.rglob("*") if p.is_file()}
runs = {(a, t, e): [] for a in archives for t in THREADS for e in exes}
for round in range(rounds):
    for key in random.sample(list(runs), len(runs)):
        a, t, e = key
        out = WORK / "out"
        start = time.perf_counter()
        call(e, "extract", archives[a], "-d", out, "-t", t)
        runs[key].append(time.perf_counter() - start)
        if round == 0:
            call(exes[0], "extract", archives[a], "-d", WORK / "want")
            assert content(out) == content(WORK / "want"), key
            shutil.rmtree(WORK / "want")
        shutil.rmtree(out)
        time.sleep(1)
shutil.rmtree(WORK)
for a in archives:
    for t in THREADS:
        base, line = runs[a, t, exes[0]], f"{a:23} {t:2} threads: {exes[0].stem} {1000 * st.median(runs[a, t, exes[0]]):4.0f} ms"
        for e in exes[1:]:
            pairs = list(zip(base, runs[a, t, e]))
            ratio = lambda p: st.median(x for x, _ in p) / st.median(y for _, y in p)
            b = sorted(ratio(random.choices(pairs, k=rounds)) for _ in range(4000))
            line += f"   {e.stem} {1000 * st.median(runs[a, t, e]):4.0f} ms, {ratio(pairs):.2f}x ({b[100]:.2f} to {b[-101]:.2f})"
        print(line)
