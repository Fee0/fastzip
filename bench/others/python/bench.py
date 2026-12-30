"""The timing and checking rules of ../../harness/src/lib.rs, for Python's zipfile and zipfile-isal. PyPI's fastzip doesn't run on Windows."""
import io, json, os, pathlib, shutil, sys, threading, time, zlib

CORES, LEVEL = os.cpu_count(), 6

def load(isal):
    if isal:
        import zipfile_isal  # Changes the standard module.
    import zipfile
    return zipfile

def walk(root):
    found = []
    def go(folder, name):
        for e in sorted(os.scandir(folder), key=lambda e: e.name):
            go(e.path, name + e.name + "/") if e.is_dir() else found.append((name + e.name, pathlib.Path(e.path)))
    go(root, "")
    return found

def threads(n, f):
    errors = []
    def go():
        try:
            f()
        except BaseException as e:
            errors.append(e)
    t = [threading.Thread(target=go) for _ in range(n)]
    [x.start() for x in t]
    [x.join() for x in t]
    if errors:
        raise errors[0]

def read(zf, n):
    def go(path, check):
        names = [i for i in zf.ZipFile(path).infolist() if not i.is_dir()]
        todo, totals = iter(names), []
        def work():
            size = crcs = 0
            with zf.ZipFile(path) as z:
                for i in todo if n == 1 else iter(lambda: next(todo, None), None):
                    crc = 0
                    with z.open(i) as f:
                        while d := f.read(1 << 18):
                            size += len(d)
                            if check:
                                crc = zlib.crc32(d, crc)
                    crcs += crc
            totals.append((size, crcs))
        threads(n, work)
        return [sum(x) for x in zip(*totals)]
    return go

def extract(zf, n):
    def go(path, out):
        if n == 1:
            return zf.ZipFile(path).extractall(out)
        todo = iter([i for i in zf.ZipFile(path).infolist() if not i.is_dir()])
        def work():
            with zf.ZipFile(path) as z:
                for i in iter(lambda: next(todo, None), None):
                    z.extract(i, out)
        threads(n, work)
    return go

def pack(zf, level):
    def go(files, out):
        with zf.ZipFile(out, "w", zf.ZIP_DEFLATED, compresslevel=level) as z:
            for name, x in files:
                z.writestr(name, x) if isinstance(x, bytes) else z.write(x, name)
    return go

CASES = []
for name, isal, level in (("python:zipfile", False, LEVEL), ("python:zipfile-isal", True, -13)):
    for op, f in (("read", read), ("extract", extract)):
        CASES.append((name, False, op, isal, lambda zf, f=f: f(zf, 1)))
        CASES.append((name + "+threads", True, op, isal, lambda zf, f=f: f(zf, CORES)))
    for op in ("write", "create"):
        CASES.append((name, False, op, isal, lambda zf, level=level: pack(zf, level)))

def timed(f, *a):
    t = time.perf_counter()
    r = f(*a)
    return time.perf_counter() - t, r

def sample(f):
    t = []
    while (len(t) < 3 and not (len(t) == 2 and sum(t) > 15)) or (sum(t) < 1.5 and len(t) < 50):
        t.append(f())
    return t

def run(op, f, st, corpus, work):
    path, root, out = corpus / f"{st}.zip", corpus / st, work / "out.zip"
    if op == "read":
        path.read_bytes()
        size, crcs = f(path, True)
        return {"times": sample(lambda: timed(f, path, False)[0]), "bytes": size, "sum": crcs}
    if op == "extract":
        path.read_bytes()
        t = []
        while len(t) < 3 and sum(t) < 15:
            if t:
                time.sleep(3)
            d = work / f"x{len(t)}"
            d.mkdir()
            t.append(timed(f, path, d)[0])
            if len(t) == 1:
                done = [p.read_bytes() for _, p in walk(d)]
        return {"times": t, "bytes": sum(map(len, done)), "sum": sum(map(zlib.crc32, done))}
    files = [(n, p.read_bytes()) for n, p in walk(root)]
    if op == "write":
        def once():
            nonlocal last
            last = io.BytesIO()
            return timed(f, files, last)[0]
        last = None
        t = sample(once)
        out.write_bytes(last.getbuffer())
    else:
        def once():
            out.unlink(missing_ok=True)
            return timed(lambda: f(walk(root), out))[0]  # Listing the files is part of the time.
        t = sample(once)
    return {"times": t, "zip_bytes": out.stat().st_size}

if sys.argv[1] == "list":
    for v, mt, op, *_ in CASES:
        print(json.dumps({"variant": v, "mt": mt, "op": op}))
else:
    _, _, variant, op, st, corpus, work = sys.argv
    _, _, _, isal, make = next(c for c in CASES if c[0] == variant and c[2] == op)
    print("\n@@" + json.dumps(run(op, make(load(isal)), st, pathlib.Path(corpus), pathlib.Path(work))))
