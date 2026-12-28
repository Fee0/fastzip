"""Files over 4 GB, more than 65,535 entries, and peak memory. Needs about 25 GB of free space.

  python limits.py [folder to work in]
"""
import hashlib, os, pathlib, random, shutil, sys, tempfile, zipfile
from common import CORPUS, FASTZIP, run

SEVEN = "C:/Program Files/7-Zip/7z.exe"
digest = lambda p: hashlib.file_digest(open(p, "rb"), "blake2b").hexdigest()
failures = 0

def step(title, r, extra=""):
    global failures
    code, text, seconds, mb = r
    failures += code != 0
    print(f"{'ok  ' if code == 0 else 'FAIL'} {title:44} {seconds:7.2f} s  peak {mb:6.0f} MB  {extra}{'' if code == 0 else text.strip()[-300:]}", flush=True)

def check(title, ok):
    global failures
    failures += not ok
    print(f"{'ok  ' if ok else 'FAIL'} {title}", flush=True)

with tempfile.TemporaryDirectory(prefix="fastzip-limits-", dir=sys.argv[1] if len(sys.argv) > 1 else None) as tmp:
    tmp = pathlib.Path(tmp).resolve()
    big = tmp / "big"
    big.mkdir()
    text = next(p for p in (CORPUS / "enwik8").rglob("*") if p.is_file()).read_bytes()
    noise = random.Random(3).randbytes(100 << 20)
    with open(big / "a text over 4 GB", "wb") as f:
        for i in range(46):
            f.write(f"{i}\n".encode() + text)
    with open(big / "b noise over 4 GB", "wb") as f:
        for i in range(42):
            f.write(i.to_bytes(4) + noise)
    (big / "c after both").write_bytes(b"small, but its header lies beyond 4 GB")
    want = {p.name: digest(p) for p in big.iterdir()}
    z = tmp / "big.zip"
    step("compress 9 GB", run(FASTZIP, "c", big, "-o", z))
    step("fastzip test", run(FASTZIP, "t", z))
    step("7-Zip test", run(SEVEN, "t", "-bd", z))
    with zipfile.ZipFile(z) as a:
        check("Python sees the sizes", {i.filename.split("/")[1]: i.file_size for i in a.infolist() if not i.is_dir()} == {p.name: p.stat().st_size for p in big.iterdir()})
    step("extract own archive", run(FASTZIP, "x", z, "-d", tmp / "out"))
    check("content is the same", {p.name: digest(p) for p in (tmp / "out" / "big").iterdir()} == want)
    shutil.rmtree(tmp / "out")
    z.unlink()
    step("7-Zip creates its own", run(SEVEN, "a", "-tzip", "-mx1", "-bd", z, big))
    step("extract 7-Zip's archive", run(FASTZIP, "x", z, "-d", tmp / "out"))
    check("content is the same", {p.name: digest(p) for p in (tmp / "out" / "big").iterdir()} == want)
    shutil.rmtree(tmp / "out")
    shutil.rmtree(big)
    z.unlink()

    many = tmp / "many"
    for i in range(70_000):
        if i % 1000 == 0:
            (many / str(i // 1000)).mkdir(parents=True)
        (many / str(i // 1000) / str(i)).write_bytes(str(i).encode())
    z = tmp / "many.zip"
    step("compress 70,000 files", run(FASTZIP, "c", many, "-o", z))
    step("7-Zip test", run(SEVEN, "t", "-bd", z))
    with zipfile.ZipFile(z) as a:
        check("Python counts 70,000 files", sum(not i.is_dir() for i in a.infolist()) == 70_000 and a.testzip() is None)
    step("extract", run(FASTZIP, "x", z, "-d", tmp / "out"))
    check("content is the same", all((tmp / "out" / "many" / str(i // 1000) / str(i)).read_bytes() == str(i).encode() for i in range(70_000)))
sys.exit(f"{failures} failed" if failures else 0)
