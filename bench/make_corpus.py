"""Builds the test corpus: corpus/<set>/... , corpus/<set>.zip (reference archive) and corpus/manifest.json.

Real data: Silesia corpus, enwik8, CPython 3.13.1 source, photos and a film trailer. Synthetic data uses a fixed
seed. Name sets as arguments to build only those.
"""
import hashlib, io, json, pathlib, random, shutil, sys, tarfile, time, urllib.error, urllib.request, zipfile, zlib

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
        for attempt in range(5):
            try:
                with urllib.request.urlopen(req, timeout=100) as r, open(p.with_suffix(".part"), "wb") as f:
                    shutil.copyfileobj(r, f, 1 << 20)
                break
            except urllib.error.HTTPError as e:
                if e.code != 429 or attempt == 4:
                    raise
                wait = e.headers.get("Retry-After", "")
                time.sleep(int(wait) + 1 if wait.isdigit() else 30)
        time.sleep(1)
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

# Featured pictures from Wikimedia Commons, each with the SHA-1 published there. Only a few, as the server limits downloads.
PHOTOS = [
    ("2/21/%22Everything_is_Going_to_be_Alright%22_artwork%2C_Christchurch_Art_Gallery%2C_Christchurch%2C_New_Zealand.jpg", "746a00e22ac437e4a3ef3d76b0b08b4b3fe8775c"),
    ("e/ee/%22Horas_de_Chumbo%22%2C_by_Rui_Chafes%2C_Parque_das_Na%C3%A7%C3%B5es%2C_Lisbon%2C_Portugal_julesvernex2-2.jpg", "dd55ac63e2d3aa532aa5e87ec727b7788cadfad7"),
    ("5/5d/%22Photograph_made_from_B-17_Flying_Fortress_of_the_8th_AAF_Bomber_Command_on_31_Dec._when_they_attacked_the_vital_CAM_bal_-_NARA_-_535712.jpg", "41a247d17f6513f93997dadd90db9148cb1588cd"),
    ("4/49/%22The_School_of_Athens%22_by_Raffaello_Sanzio_da_Urbino.jpg", "af44cdaee5a6aea3cc27d6611d42baa6bca05236"),
    ("9/97/%27One_of_the_wards_in_the_hospital_at_Scutari%27._Wellcome_M0007724_-_restoration%2C_cropped.jpg", "656ca893034a7e6c46222ddebd1ca45265e437f8"),
    ("5/5e/%28MHNT%29_Aiolopus_strepens_female.jpg", "31e89aa4365fbdfc33a893ca9bd5c8345eea271e"),
]
URLS |= {f"photo{i:02}": "https://upload.wikimedia.org/wikipedia/commons/" + u for i, (u, _) in enumerate(PHOTOS)}
URLS["trailer"] = "https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4"

def media():
    out = {f"photos/{i:02}.jpg": fetch(f"photo{i:02}") for i in range(len(PHOTOS))}
    for (name, data), (_, sha1) in zip(out.items(), PHOTOS):
        assert hashlib.sha1(data).hexdigest() == sha1, name
    return out | {"trailer.mp4": fetch("trailer"), "python.tgz": fetch("source")}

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

SETS = [source, silesia, enwik8, tiny, logs, incompressible, media]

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
    chosen = [f for f in SETS if f.__name__ in sys.argv[1:] or len(sys.argv) == 1]
    manifest = ROOT / "manifest.json"
    known = json.loads(manifest.read_text()) if manifest.exists() else {}
    manifest.write_text(json.dumps(known | dict(map(build, chosen)), indent=1))
