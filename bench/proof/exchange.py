"""Exchanges archives with other tools in both directions and compares every byte.

  python exchange.py [zipflare.exe]
"""
import pathlib, shutil, subprocess, sys, tempfile, warnings, zipfile
from common import FASTZIP, edge_cases, run, tree

PS = "$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop'; "
ps = lambda c: run("powershell", "-NoProfile", "-Command", PS + c)
WAIT = "$n=-1; for($i=0;$i -lt 80;$i++){{ $c=({count}); if($c -eq $n -and $c -gt 0){{break}}; $n=$c; sleep -m 700 }}"

def python_extract(z, d):
    with warnings.catch_warnings(record=True) as w:
        a = zipfile.ZipFile(z)
        bad = a.testzip()
        a.extractall(d)
    return 1 if bad or w else 0, " ".join(str(x.message) for x in w)

def python_create(src, z):
    with zipfile.ZipFile(z, "w", zipfile.ZIP_DEFLATED) as a:
        for p in sorted(src.rglob("*")):
            a.write(p, p.relative_to(src))
    return 0, ""

def explorer_extract(z, d):
    count = f"(gci -r -force -file '{d}'|measure Length -sum).Sum"
    return ps(f"$s=New-Object -ComObject Shell.Application; $s.NameSpace('{d}').CopyHere($s.NameSpace('{z}').Items(), 0x614); " + WAIT.format(count=count))

def dotnet_create(src, z):
    return ps(f"Add-Type -A System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::CreateFromDirectory('{src}','{z}')")

EXTRACT = {
    "7-Zip": lambda z, d: run("C:/Program Files/7-Zip/7z.exe", "x", "-bd", z, f"-o{d}"),
    "Info-ZIP": lambda z, d: run("unzip", "-q", z, "-d", d),
    "Windows tar": lambda z, d: run("C:/Windows/System32/tar.exe", "-xf", z, "-C", d),
    "Explorer": explorer_extract,
    ".NET": lambda z, d: ps(f"Expand-Archive -LiteralPath '{z}' -DestinationPath '{d}' -Force"),
    "Python": python_extract,
}
CREATE = {
    "7-Zip": lambda s, z: run("C:/Program Files/7-Zip/7z.exe", "a", "-tzip", "-bd", z, "./*", cwd=s),
    "Windows tar": lambda s, z: run("C:/Windows/System32/tar.exe", "-a", "-cf", z, "-C", s, "."),
    ".NET": dotnet_create,
    "PowerShell": lambda s, z: ps(f"Compress-Archive -Path '{s}\\*' -DestinationPath '{z}'"),
    "Python": python_create,
}
if len(sys.argv) > 1:
    EXTRACT["Zipflare"] = lambda z, d: run(sys.argv[1], "extract", z, "-d", d)
    CREATE["Zipflare"] = lambda s, z: run(sys.argv[1], "compress", *s.iterdir(), "-o", z)

def compare(want, got):
    lost = [n for n in want[0] if n not in got[0]]
    extra = [n for n in got[0] if n not in want[0] and "_" not in n]
    changed = [n for n in want[0] if n in got[0] and want[0][n] != got[0][n]]
    folders = sorted(want[1] - got[1])
    return "; ".join(f"{k}: {v[:4]}{' ...' if len(v) > 4 else ''}" for k, v in dict(missing=lost, extra=extra, CHANGED=changed, folders_missing=folders).items() if v)

if __name__ == "__main__":
    failures = 0
    with tempfile.TemporaryDirectory(prefix="fastzip-proof-") as tmp:
        tmp = pathlib.Path(tmp).resolve()
        src = tmp / "src"
        src.mkdir()
        edge_cases(src)
        full = want = tree(src)
        def case(title, f):
            global failures
            code, text = f()[:2]
            problem = compare(want, tree(tmp / "out"))
            ok = code == 0 and not problem
            failures += not ok
            print(f"{'ok  ' if ok else 'FAIL'} {title}" + ("" if ok else f"\n       exit {code}; {problem or text.strip()[-300:]}"), flush=True)
            shutil.rmtree(tmp / "out")
        for level in (0, 1, 7, 9):
            z = tmp / f"level{level}.zip"
            code, text, *_ = run(FASTZIP, "c", *src.iterdir(), "-o", z, "-l", level)
            assert code == 0, text
            for tool, f in EXTRACT.items():
                if level in (1, 9) and tool in ("Explorer", ".NET"):
                    continue
                (tmp / "out").mkdir()
                case(f"fastzip level {level} -> {tool}", lambda: f(z, tmp / "out"))
            (tmp / "out").mkdir()
            case(f"fastzip level {level} -> fastzip", lambda: run(FASTZIP, "x", z, "-d", tmp / "out"))
        for tool, f in CREATE.items():
            z = tmp / f"by {tool}.zip"
            code, text = f(src, z)[:2]
            if code:
                print(f"note {tool} exit {code} while creating: {text.strip()[-200:]}")
            if not z.exists():
                continue
            (tmp / "out").mkdir()
            if tool == "Windows tar":  # It stores characters outside the system's code page as question marks.
                want = tuple(type(w)(x for x in (w.items() if isinstance(w, dict) else w) if "ünïcödé/" not in str(x)) for w in full)
            else:
                want = full
            case(f"{tool} -> fastzip", lambda: run(FASTZIP, "x", z, "-d", tmp / "out"))
    sys.exit(f"{failures} failed" if failures else 0)
