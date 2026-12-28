"""Compatibility spike: which tools read the archive features fastzip would write?
Usage: python compat.py [zipflare.exe]. Every tool gets every archive; extracted contents are compared."""
import os, random, shutil, struct, subprocess, sys, warnings, zipfile, zlib
from pathlib import Path
B = Path(__file__).resolve().parents[2]
W = B / "work" / "compat"
BL = 1 << 20

def blocks(d, stored=(), hist=False):
    """One raw deflate stream from separately compressed 1 MiB blocks; those in `stored` are deflate stored blocks."""
    out, sizes, n = b"", [], max(1, -(-len(d) // BL))
    for i in range(n):
        p, last = d[i * BL:(i + 1) * BL], i == n - 1
        if i in stored:
            z = b"".join(struct.pack("<BHH", 0, len(c), len(c) ^ 0xFFFF) + c for c in (p[k:k + 65535] for k in range(0, len(p), 65535)))
            if last: z += b"\x03\x00"
        else:
            c = zlib.compressobj(6, zlib.DEFLATED, -15, zdict=d[i * BL - 32768:i * BL]) if hist and i else zlib.compressobj(6, zlib.DEFLATED, -15)
            z = c.compress(p) + c.flush(zlib.Z_FINISH if last else zlib.Z_FULL_FLUSH)
        out += z
        sizes.append(len(z))
    return out, sizes

def archive(path, entries, gap=b"", zip64=False, extra=b"", descriptor=False):
    """entries: (name, data, method, payload). `gap` goes before the central directory."""
    f, cd = open(path, "wb"), b""
    for name, data, method, payload in entries:
        crc, off, n = zlib.crc32(data), f.tell(), name.encode()
        fl = 0x800 | (8 if descriptor else 0)
        big = zip64
        x = extra + (struct.pack("<HHQQ", 1, 16, len(data), len(payload)) if big else b"")
        s = (0xFFFFFFFF, 0xFFFFFFFF) if big else (len(payload), len(data))
        h = (crc, *s) if not descriptor else (0, 0, 0)
        lx = x if not descriptor else extra
        f.write(struct.pack("<IHHHHHIIIHH", 0x04034B50, 45 if big else 20, fl, method, 0, 0x5C21, *h, len(n), len(lx)) + n + lx + payload)
        if descriptor: f.write(struct.pack("<IIII", 0x08074B50, crc, len(payload), len(data)))
        cd += struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 45, 45 if big else 20, fl, method, 0, 0x5C21, crc, *s, len(n), len(x), 0, 0, 0, 0, off) + n + x
    f.write(gap)
    at = f.tell()
    f.write(cd)
    if zip64:
        # Only a value that does not fit may be all ones: 7-Zip rejects the archive if the counts are, too.
        e = f.tell()
        f.write(struct.pack("<IQHHIIQQQQ", 0x06064B50, 44, 45, 45, 0, 0, len(entries), len(entries), len(cd), at) + struct.pack("<IIQI", 0x07064B50, 0, e, 1))
        f.write(struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, len(entries), len(entries), len(cd), 0xFFFFFFFF, 0))
    else:
        f.write(struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, len(entries), len(entries), len(cd), at, 0))
    f.close()

R = random.Random(1)
text = (B / "corpus/enwik8").rglob("*")
text = next(p for p in text if p.is_file()).read_bytes()[:3 * BL + 12345]
rnd = R.randbytes(BL)
mixed = text[:BL] + rnd + text[BL:2 * BL]
z, sizes = blocks(text)
index = b"FZIX" + struct.pack("<BII", 1, BL, len(sizes)) + b"".join(struct.pack("<I", s) for s in sizes)
index += struct.pack("<I", zlib.crc32(index))
T = ("text.txt", text, 8, z)
CASES = {
    "joined blocks": dict(entries=[T]),
    "joined, 32K history": dict(entries=[("text.txt", text, 8, blocks(text, hist=True)[0])]),
    "exact block multiple": dict(entries=[("two.bin", text[:2 * BL], 8, blocks(text[:2 * BL])[0])]),
    "stored block mid-stream": dict(entries=[("mixed.bin", mixed, 8, blocks(mixed, {1})[0])]),
    "stored block at the end": dict(entries=[("end.bin", text[:BL] + rnd, 8, blocks(text[:BL] + rnd, {1})[0])]),
    "Store entry + empty files": dict(entries=[("rnd.bin", rnd, 0, rnd), ("empty0", b"", 0, b""), ("empty8", b"", 8, b"\x03\x00"), T]),
    "index before directory": dict(entries=[T, ("small.txt", text[:999], 8, blocks(text[:999])[0])], gap=index),
    "index in extra field": dict(entries=[T], extra=struct.pack("<HH", 0x5A46, len(index)) + index),
    "Zip64 + index": dict(entries=[T], gap=index, zip64=True),
    "data descriptor": dict(entries=[T], descriptor=True),
    "entries out of order": dict(entries=[("z.txt", text[:5000], 8, blocks(text[:5000])[0]), ("a/b.txt", text[:700], 8, blocks(text[:700])[0]), ("m.txt", text[:60], 0, text[:60])]),
}

def run(*c, **k):
    p = subprocess.run([str(x) for x in c], capture_output=True, text=True, errors="replace", **k)
    return p.returncode, p.stdout + p.stderr
def python(z, d):
    with warnings.catch_warnings(record=True) as w:
        a = zipfile.ZipFile(z)
        bad = a.testzip()
        a.extractall(d)
    return (1 if bad else 0), " ".join(f"warning {x.message}" for x in w)
PS = "$ProgressPreference='SilentlyContinue'; "
# Explorer's own zip folder code, driven through its COM interface.
SHELL = PS + "$s=New-Object -ComObject Shell.Application; $s.NameSpace('{d}').CopyHere($s.NameSpace('{z}').Items(), 0x614); $n=-1; for($i=0;$i -lt 40;$i++){{ $c=(gci -r -file '{d}'|measure Length -sum).Sum; if($c -eq $n){{break}}; $n=$c; sleep -m 250 }}"
TOOLS = {
    "7-Zip": lambda z, d: run("C:/Program Files/7-Zip/7z.exe", "x", "-bd", z, f"-o{d}"),
    "Info-ZIP": lambda z, d: run("unzip", z, "-d", d),
    "Windows tar": lambda z, d: run("C:/Windows/System32/tar.exe", "-xf", z, "-C", d),
    "Explorer (COM)": lambda z, d: run("powershell", "-NoProfile", "-Command", SHELL.format(z=z, d=d)),
    ".NET": lambda z, d: run("powershell", "-NoProfile", "-Command", PS + f"Expand-Archive -LiteralPath '{z}' -DestinationPath '{d}' -Force"),
    "Python": python,
}
if len(sys.argv) > 1:
    TOOLS["Zipflare"] = lambda z, d: run(sys.argv[1], "extract", z, "-d", d)

shutil.rmtree(W, ignore_errors=True)
W.mkdir(parents=True)
notes = []
print(f"{'':28}" + "".join(f"{t:>16}" for t in TOOLS))
for i, (case, kw) in enumerate(CASES.items()):
    z = W / f"case{i}.zip"
    archive(z, **kw)
    row = f"{case:28}"
    for t, f in TOOLS.items():
        d = W / f"out{i}-{t.split()[0].strip('.')}"
        d.mkdir()
        code, text_ = f(z, d)
        same = all((d / n).is_file() and (d / n).read_bytes() == data for n, data, *_ in kw["entries"])
        warn = [l.strip() for l in text_.splitlines() if any(w in l.lower() for w in ("warn", "error", "extra bytes", "header", "invalid", "corrupt"))]
        row += f"{'ok' if same and code == 0 and not warn else 'ok, WARNS' if same else 'FAIL':>16}"
        if warn or not same or code: notes.append(f"{case} / {t}: exit {code}, {' | '.join(warn)[:300] or text_[-300:]}")
    print(row, flush=True)
print("\n".join(notes))
shutil.rmtree(W)
