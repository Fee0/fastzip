"""Builds the test corpus: corpus/<set>/... , corpus/<set>.zip (reference archive) and corpus/manifest.json.

Real data: Silesia corpus, enwik8, CPython 3.13.1 source. Synthetic data uses a fixed seed.
"""
import hashlib, io, json, pathlib, random, shutil, sys, tarfile, urllib.request, zipfile, zlib
from concurrent.futures import ThreadPoolExecutor

ROOT = pathlib.Path(__file__).parent / "corpus"
DL = ROOT / "_download"
URLS = {
    "silesia": "https://sun.aei.polsl.pl/~sdeor/corpus/silesia.zip",
    "enwik8": "https://mattmahoney.net/dc/enwik8.zip",
    "source": "https://www.python.org/ftp/python/3.13.1/Python-3.13.1.tgz",
}

def fetch(name):
    DL.mkdir(parents=True, exist_ok=True)
    p = DL / f"{name}.bin"
    if not p.exists():
        req = urllib.request.Request(URLS[name], headers={"User-Agent": "zip-bench"})
        with urllib.request.urlopen(req, timeout=100) as r, open(p.with_suffix(".part"), "wb") as f:
            shutil.copyfileobj(r, f, 1 << 20)
        p.with_suffix(".part").replace(p)
    return p.read_bytes()

def silesia():
    z = zipfile.ZipFile(io.BytesIO(fetch("silesia")))
    return {i.filename: z.read(i) for i in z.infolist() if not i.is_dir()}

def enwik8():
    z = zipfile.ZipFile(io.BytesIO(fetch("enwik8")))
    return {"enwik8": z.read("enwik8")}

def source():
    t = tarfile.open(fileobj=io.BytesIO(fetch("source")))
    out, seen = {}, set()
    for m in t:
        if not m.isfile():
            continue
        n = m.name.split("/", 1)[1]
        # Plain ASCII, case-unique names: name handling is not what is being measured.
        if n.isascii() and n.lower() not in seen:
            seen.add(n.lower())
            out[n] = t.extractfile(m).read()
    return out

WORDS = "alpha user order status pending shipped region eu-west us-east latency error timeout retry cache miss hit token session".split()

def tiny():
    r = random.Random(1)
    out = {}
    for i in range(8000):
        rec = {"id": i, "name": r.choice(WORDS), "tags": r.choices(WORDS, k=r.randint(1, 40)), "v": r.random()}
        out[f"d{i % 100:02}/rec{i:05}.json"] = json.dumps(rec).encode()
    return out

def logs():
    r = random.Random(2)
    out = {}
    for f in range(4):
        b, t = io.StringIO(), 1700000000
        while b.tell() < 16 << 20:
            t += r.randint(0, 3)
            b.write(f"{t} INFO service={r.choice(WORDS)} region=eu-west-{r.randint(1,3)} status={r.choice([200,200,200,404,500])} "
                    f"latency_ms={r.randint(1,900)} path=/api/v1/{r.choice(WORDS)}/{r.randint(1,9999)}\n")
        out[f"app-{f}.log"] = b.getvalue().encode()
    return out

def incompressible():
    r = random.Random(3)
    return {f"media{i}.bin": r.randbytes((1 + i) << 20) for i in range(10)}

SETS = [source, silesia, enwik8, tiny, logs, incompressible]

def build(fn):
    name = fn.__name__
    files = fn()
    d = ROOT / name
    if d.exists():
        shutil.rmtree(d)
    for n, data in files.items():
        p = d / n
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(data)
    with zipfile.ZipFile(ROOT / f"{name}.zip", "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
        for n in sorted(files):
            i = zipfile.ZipInfo(n, (2024, 1, 1, 0, 0, 0))
            i.create_system = 0
            i.external_attr = 0
            stored = name == "incompressible"
            z.writestr(i, files[n], zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED, 6)
    info = {
        "files": len(files),
        "bytes": sum(map(len, files.values())),
        "zip_bytes": (ROOT / f"{name}.zip").stat().st_size,
        # Order-independent content fingerprint, matching harness::Sink.
        "sum": sum(zlib.crc32(v) for v in files.values()) % 2**64,
    }
    print(name, info, flush=True)
    return name, info

if __name__ == "__main__":
    ROOT.mkdir(exist_ok=True)
    with ThreadPoolExecutor(3) as ex:
        list(ex.map(fetch, URLS))
    (ROOT / "manifest.json").write_text(json.dumps(dict(map(build, SETS)), indent=1))
