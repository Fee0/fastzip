"""Turns results/results.jsonl into results/RESULTS.md (tables of MB/s of uncompressed data, medians)."""
import json, math, pathlib, statistics
B = pathlib.Path(__file__).parent
M = json.loads((B / "corpus/manifest.json").read_text())
SETS = ["silesia", "source", "enwik8", "logs", "tiny", "incompressible", "media"]
R = {}
for l in open(B / "results/results.jsonl"):
    r = json.loads(l)
    k = r["op"], r["mt"], r["variant"], r["set"]
    old = R.get(k)
    if old and not old.get("error") and not r.get("error"):  # pool the timings of repeated runs
        r["times"] += old["times"]
        r["median"] = statistics.median(r["times"])
        r["mbps"] = M[r["set"]]["bytes"] / 1e6 / r["median"]
    R[k] = r
TITLES = {"read": "Unzip in memory", "write": "Zip in memory, deflate level 6", "extract": "Unzip to disk", "create": "Zip from disk, deflate level 6"}
def iqr(t):
    q = statistics.quantiles(t, n=4, method="inclusive")
    return q[2] - q[0]

out, spread = [], []
for op, title in TITLES.items():
    for mt in (False, True):
        rows = []
        for v in {k[2] for k in R if k[0] == op and k[1] == mt}:
            rs = {s: R.get((op, mt, v, s)) for s in SETS}
            good = {s: r["mbps"] for s, r in rs.items() if r and not r.get("error")}
            # Ranked by geometric mean; a library that failed a set is ranked last.
            g = math.exp(sum(map(math.log, good.values())) / len(good)) if good else 0
            rows.append((len(good) == len(SETS), g, v, rs))
            spread += [(iqr(r["times"]) / r["median"], op, v, s) for s, r in rs.items() if r and not r.get("error")]
        rows.sort(key=lambda r: r[:2], reverse=True)
        if not rows:
            continue
        ratio = op in ("write", "create")
        out += [f"\n## {title}, {'multi-threaded' if mt else 'single-threaded'}\n",
                "| Library | Geomean | " + " | ".join(SETS) + (" | Silesia size |" if ratio else " |"),
                "|---|" + "---:|" * (len(SETS) + 1 + ratio)]
        for ok, g, v, rs in rows:
            cells = [f"{r['mbps']:.{1 if r['mbps'] < 10 else 0}f}" if r and not r.get("error") else "fails" for r in rs.values()]
            if ratio:
                r = rs["silesia"]
                cells.append(f"{100 * r['zip_bytes'] / M['silesia']['bytes']:.1f}%" if r and "zip_bytes" in r else "")
            out.append(f"| {v} | {f'**{g:.0f}**' if ok else '-'} | " + " | ".join(cells) + " |")
errs = [r for r in R.values() if r.get("error")]
if errs:
    out += ["\n## Failures\n"] + [f"- `{r['variant']}` {r['op']} {r['set']}: {r['error']}" for r in sorted(errs, key=lambda r: (r["variant"], r["op"], r["set"]))]
spread.sort(reverse=True)
out += [f"\n## Noise\n\nMedian interquartile range / median over {len(spread)} cases: {sorted(s[0] for s in spread)[len(spread)//2]:.0%}. Widest:\n"]
out += [f"- {s:.0%} {o} {v} {t}" for s, o, v, t in spread[:10]]
(B / "results/RESULTS.md").write_text("# Results\n\nMB/s of uncompressed data, median of the timed runs. Higher is faster.\n\nThe \"Unzip to disk\" tables were measured right after deleting files, which slows down sets with many files. Trust compare.jsonl and duel.txt there.\n" + "\n".join(out) + "\n")
