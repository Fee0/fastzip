"""Builds the test corpus: corpus/<set>/... , corpus/<set>.zip (reference archive) and corpus/manifest.json.

Real data: Silesia corpus, enwik8, CPython 3.13.1 source, photos, a film trailer, the Rust compiler, and a jar, wheel,
APK and docx as published. Synthetic data uses a fixed seed. Name sets as arguments to build only those.
The foreign_* archives hold the files of `mixed`, packed by other tools, so `mixed` must be built first. They need
7-Zip, Windows, and Info-ZIP's zip in WSL.
"""
import concurrent.futures, hashlib, io, json, pathlib, random, shutil, sqlite3, subprocess, sys, tarfile, tempfile, time, urllib.error, urllib.request, zipfile, zlib

ROOT = pathlib.Path(__file__).parent / "corpus"
DL = ROOT / "_download"
URLS = {
    "silesia": "https://sun.aei.polsl.pl/~sdeor/corpus/silesia.zip",
    "enwik8": "https://mattmahoney.net/dc/enwik8.zip",
    "source": "https://www.python.org/ftp/python/3.13.1/Python-3.13.1.tgz",
    "rustc": "https://static.rust-lang.org/dist/rustc-1.89.0-x86_64-unknown-linux-gnu.tar.xz",
    "jar": "https://repo1.maven.org/maven2/org/jetbrains/kotlin/kotlin-compiler-embeddable/2.0.21/kotlin-compiler-embeddable-2.0.21.jar",
    "wheel": "https://files.pythonhosted.org/packages/9e/3e/3757f304c704f2f0294a6b8340fcf2be244038be07da4cccf390fa678a9f/numpy-2.1.3-cp312-cp312-manylinux_2_17_x86_64.manylinux2014_x86_64.whl",
    "apk": "https://f-droid.org/repo/org.fdroid.fdroid_2000053.apk",
    "docx": "https://raw.githubusercontent.com/apache/poi/3b9cfaafaddb4c98f27e3abf85e17ee0bce93ca2/test-data/document/saut_page.docx",
}
SHA256 = {
    "rustc": "b42c254e1349df86bd40bc28fdf386172a1a46f2eeabe3c7a08a75cf1fb60e27",
    "jar": "9fa8cdd1de0dccffe154c997d423ec6b5f53cd6d9177e3a77a9b0de03fb1bc81",
    "wheel": "2312b2aa89e1f43ecea6da6ea9a810d06aae08321609d8dc0d0eda6d946a541b",
    "apk": "dac55a0d17b1edf7e7286b48cfbd70c7c52fbb32a00af062c68830a437c47959",
    "docx": "748f34f3dc285f4d48474930758b2c37382d17965545a1729cb7400cada793da",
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
    data = p.read_bytes()
    if name in SHA256 and hashlib.sha256(data).hexdigest() != SHA256[name]:
        raise ValueError(f"{p} is not the expected file")
    return data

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

def mixed():
    """A project folder with its build output: thousands of small files beside two of 150 and 186 MB."""
    out = source()
    with tarfile.open(fileobj=io.BytesIO(fetch("rustc"))) as t:
        for m in t:
            if m.isfile():
                out["target/" + m.name.split("/", 1)[1]] = t.extractfile(m).read()
    return out

def database():
    """A shop database of about 1 GB: numbers, prices, dates, random keys, indexes, and real text from enwik8."""
    r = random.Random(4)
    text = enwik8()["enwik8"].decode("utf-8", "ignore")
    def passage(low, high):
        at = r.randrange(len(text) - high)
        return text[at : at + r.randint(low, high)]
    def orders(first, count):
        for i in range(first, first + count):
            yield i, int(r.paretovariate(1.2) * 50) % 200000, 1600000000 + i * 37 + r.randrange(3000), r.choice(("new", "paid", "shipped", "returned")), r.getrandbits(128).to_bytes(16, "big"), passage(0, 90)
    def items(first, count):
        for i in range(first, first + count):
            yield i, i // 4, int(r.paretovariate(1.1) * 20) % 100000, r.randint(1, 9), round(r.lognormvariate(3, 1), 2), r.randrange(0, 11) / 100
    with tempfile.TemporaryDirectory(dir=ROOT) as d:
        p = pathlib.Path(d) / "shop.db"
        c = sqlite3.connect(p)
        c.executescript("""PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-1000000;
            CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT, email TEXT, balance REAL, created INTEGER);
            CREATE TABLE orders(id INTEGER PRIMARY KEY, customer INTEGER, placed INTEGER, status TEXT, token BLOB, note TEXT);
            CREATE TABLE items(id INTEGER PRIMARY KEY, order_id INTEGER, product INTEGER, quantity INTEGER, price REAL, discount REAL);
            CREATE TABLE reviews(id INTEGER PRIMARY KEY, product INTEGER, stars INTEGER, body TEXT);""")
        names = [w for w in text[:4000000].split() if w.isalpha()]
        c.executemany("INSERT INTO customers VALUES(?,?,?,?,?)", ((i, f"{r.choice(names)} {r.choice(names)}", f"{r.choice(names).lower()}{i}@example.com", round(r.gauss(200, 90), 2), 1500000000 + r.randrange(10**8)) for i in range(200000)))
        for k in range(8):  # The tables grow side by side, as in a database in use.
            c.executemany("INSERT INTO orders VALUES(?,?,?,?,?,?)", orders(k * 250000, 250000))
            c.executemany("INSERT INTO items VALUES(?,?,?,?,?,?)", items(k * 1000000, 1000000))
            c.executemany("INSERT INTO reviews VALUES(?,?,?,?)", ((k * 45000 + i, r.randrange(100000), r.randint(1, 5), passage(100, 1500)) for i in range(45000)))
            c.commit()
        c.executescript("CREATE INDEX by_customer ON orders(customer, placed); CREATE INDEX by_order ON items(order_id); CREATE INDEX by_product ON items(product); CREATE UNIQUE INDEX by_token ON orders(token);")
        c.close()
        return {"shop.db": p.read_bytes()}

SETS = [source, silesia, enwik8, tiny, logs, incompressible, media, mixed, database]

# Published archives, measured byte for byte as they are. The APK has names that differ only in case or contain a
# colon, so Windows can't hold its files; the docx is too small to time on disk.
PACKAGES = {"jar": None, "wheel": None, "apk": ["read"], "docx": ["read"]}

def powershell(command):
    return ["powershell", "-NoProfile", "-Command", "$ErrorActionPreference='Stop'; " + command]

FOREIGN = {
    "foreign_7zip": lambda d, z: ["C:/Program Files/7-Zip/7z.exe", "a", "-tzip", "-bd", z, "./*"],
    "foreign_infozip": lambda d, z: ["wsl", "-d", "Ubuntu-24.04", "--cd", d, "sh", "-c", f"zip -qr \"$(wslpath '{z.as_posix()}')\" ."],
    "foreign_dotnet": lambda d, z: powershell(f"Add-Type -A System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::CreateFromDirectory('{d}','{z}')"),
    "foreign_tar": lambda d, z: ["C:/Windows/System32/tar.exe", "-a", "-cf", z, "-C", d, "."],
}

def describe(name, ops):
    """The manifest entry of a finished archive, from its own content."""
    path = ROOT / f"{name}.zip"
    with zipfile.ZipFile(path) as z:
        files = [i for i in z.infolist() if not i.is_dir()]
        info = {"files": len(files), "bytes": sum(i.file_size for i in files), "zip_bytes": path.stat().st_size,
                "sum": sum(zlib.crc32(z.read(i)) for i in files) % 2**64}
    if ops:
        info["ops"] = ops
    print(name, info, flush=True)
    return name, info

def package(name):
    (ROOT / f"{name}.zip").write_bytes(fetch(name))
    if not PACKAGES[name]:
        shutil.rmtree(ROOT / name, ignore_errors=True)
        with zipfile.ZipFile(ROOT / f"{name}.zip") as z:
            z.extractall(ROOT / name)
    return describe(name, PACKAGES[name])

def foreign(name):
    path = ROOT / f"{name}.zip"
    path.unlink(missing_ok=True)
    subprocess.run(FOREIGN[name](ROOT / "mixed", path), cwd=ROOT / "mixed", check=True, stdout=subprocess.DEVNULL)
    return describe(name, ["read", "extract"])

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
    chosen = lambda name: name in sys.argv[1:] or len(sys.argv) == 1
    manifest = ROOT / "manifest.json"
    known = json.loads(manifest.read_text()) if manifest.exists() else {}
    known |= dict(build(f) for f in SETS if chosen(f.__name__))
    known |= dict(package(n) for n in PACKAGES if chosen(n))
    with concurrent.futures.ThreadPoolExecutor() as pool:
        made = dict(pool.map(foreign, [n for n in FOREIGN if chosen(n)]))
    for name, info in made.items():
        assert (info["files"], info["bytes"], info["sum"]) == tuple(known["mixed"][k] for k in ("files", "bytes", "sum")), name
    manifest.write_text(json.dumps(known | made, indent=1))
