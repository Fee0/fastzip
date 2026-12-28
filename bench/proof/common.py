import ctypes, ctypes.wintypes as w, os, pathlib, random, subprocess, sys, tempfile, time

REPO = pathlib.Path(__file__).resolve().parents[2]
FASTZIP = REPO / "target" / "release" / "fastzip.exe"
CORPUS = REPO / "bench" / "corpus"

class Memory(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [(n, ctypes.c_size_t) for n in ("peak_working_set", "working_set", "a", "b", "c", "d", "pagefile", "peak_pagefile")]

def run(*c, cwd=None):
    """Exit code, output, seconds and peak memory in MB of a finished program."""
    t = time.perf_counter()
    p = subprocess.Popen([str(x) for x in c], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    out = p.communicate()[0].decode("utf-8", "replace")
    m = Memory(cb=ctypes.sizeof(Memory))
    f = ctypes.windll.psapi.GetProcessMemoryInfo
    f.argtypes = [w.HANDLE, ctypes.POINTER(Memory), w.DWORD]
    f(int(p._handle), ctypes.byref(m), m.cb)
    return p.returncode, out, time.perf_counter() - t, m.peak_working_set / 1e6

def tree(root):
    """Relative names of all files with their content, and of all folders."""
    files, folders = {}, set()
    for d, ds, fs in os.walk(root):
        r = pathlib.Path(d)
        folders |= {(r / x).relative_to(root).as_posix() for x in ds}
        files |= {(r / x).relative_to(root).as_posix(): (r / x).read_bytes() for x in fs}
    return files, folders

def edge_cases(root):
    r = random.Random(7)
    text = next(p for p in (CORPUS / "enwik8").rglob("*") if p.is_file()).read_bytes()[: 9 << 20]
    M = 1 << 20
    files = {
        "empty.txt": b"", "one byte": b"x", "exactly 1 MiB": text[:M], "exactly 2 MiB": text[: 2 * M], "1 MiB and 1 byte": text[: M + 1],
        "text.txt": text, "random.bin": r.randbytes(3 * M + 17), "random small": r.randbytes(999), "zeros": bytes(5 * M + 1),
        "text then random then text": text[:M] + r.randbytes(M) + text[M : 2 * M], "random end": text[:M] + r.randbytes(M),
        "ünïcödé/日本語/файл.txt": b"names", "deep/" * 12 + "file": b"deep", ".hidden/.file": b"hidden", "with space & (brackets) [x] %.txt": b"odd",
    }
    files |= {f"many/{i % 7}/{i}.txt": text[i * 100 : i * 100 + i * 3] for i in range(700)}
    for n, d in files.items():
        p = root / n
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(d)
    (root / "empty folder" / "nested").mkdir(parents=True)
