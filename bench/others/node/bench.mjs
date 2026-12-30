// The timing and checking rules of ../../harness/src/lib.rs, for Node.js, with an untimed warm-up for the JIT compiler.
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";

const require = createRequire(path.resolve(import.meta.dirname, "../../target/other/node/x.js"));
const LEVEL = 6;
const isDir = (n) => n.endsWith("/");

const fflate = () => require("fflate");
const promise = (f) => new Promise((ok, no) => f((e, r) => (e ? no(e) : ok(r))));

// Each reads an archive in memory and hands over its entries.
const readers = {
  "node:fflate": [false, async (d, to) => { for (const [n, x] of Object.entries(fflate().unzipSync(d))) if (!isDir(n)) await to(n, x); }],
  "node:fflate[workers]": [true, async (d, to) => { for (const [n, x] of Object.entries(await promise((cb) => fflate().unzip(d, cb)))) if (!isDir(n)) await to(n, x); }],
  "node:jszip": [false, async (d, to) => { for (const f of Object.values((await require("jszip").loadAsync(d)).files)) if (!f.dir) await to(f.name, await f.async("uint8array")); }],
  "node:adm-zip": [false, async (d, to) => { for (const e of new (require("adm-zip"))(d).getEntries()) if (!e.isDirectory) await to(e.entryName, e.getData()); }],
  "node:yauzl": [false, async (d, to) => {
    const z = await promise((cb) => require("yauzl").fromBuffer(d, { lazyEntries: true }, cb));
    await new Promise((ok, no) => {
      z.on("error", no).on("end", ok).on("entry", async (e) => {
        try {
          if (!isDir(e.fileName)) {
            const parts = [];
            for await (const p of await promise((cb) => z.openReadStream(e, cb))) parts.push(p);
            await to(e.fileName, parts);
          }
          z.readEntry();
        } catch (x) { no(x); }
      });
      z.readEntry();
    });
  }],
};
const collect = async (s) => { const v = []; for await (const c of s) v.push(c); return v; };
const table = (files) => Object.fromEntries(files.map(([n, d]) => [n, d]));
// Each packs [name, bytes] pairs into an archive in memory.
const writers = {
  "node:fflate": [false, async (f) => fflate().zipSync(table(f), { level: LEVEL })],
  "node:fflate[workers]": [true, async (f) => promise((cb) => fflate().zip(table(f), { level: LEVEL }, cb))],
  "node:jszip": [false, async (f) => { const z = new (require("jszip"))(); for (const [n, d] of f) z.file(n, d); return z.generateAsync({ type: "uint8array", compression: "DEFLATE", compressionOptions: { level: LEVEL } }); }],
  "node:adm-zip": [false, async (f) => { const z = new (require("adm-zip"))(); for (const [n, d] of f) z.addFile(n, d); return z.toBuffer(); }],
  "node:yazl": [true, async (f) => { const z = new (require("yazl").ZipFile)(); for (const [n, d] of f) z.addBuffer(d, n, { compressionLevel: LEVEL }); z.end(); return Buffer.concat(await collect(z.outputStream)); }],
};

function walk(root, dir = root, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(root, p, out);
    else out.push([path.relative(root, p).replaceAll("\\", "/"), p]);
  }
  return out;
}
const parts = (x) => (Array.isArray(x) ? x : [x]);
const toDisk = (read) => async (zip, dir) => {
  const made = new Set();
  await read(fs.readFileSync(zip), (n, x) => {
    const p = path.join(dir, n), d = path.dirname(p);
    if (!made.has(d)) { fs.mkdirSync(d, { recursive: true }); made.add(d); }
    const f = fs.openSync(p, "w");
    for (const c of parts(x)) fs.writeSync(f, c);
    fs.closeSync(f);
  });
};
const timed = async (f) => { const t = performance.now(); await f(); return (performance.now() - t) / 1000; };
async function sample(f) {
  for (let total = 0; total < 2; ) total += await f();
  const t = [];
  for (let total = 0; (t.length < 3 && !(t.length === 2 && total > 15)) || (total < 1.5 && t.length < 50); total += t.at(-1)) t.push(await f());
  return t;
}
async function run(op, f, set, corpus, work) {
  const zip = path.join(corpus, set + ".zip"), dir = path.join(corpus, set), out = path.join(work, "out.zip");
  let bytes = 0, sum = 0n;
  const check = (_, x) => { let c = 0; for (const p of parts(x)) { bytes += p.length; c = zlib.crc32(p, c); } sum += BigInt(c); };
  if (op === "read") {
    const d = fs.readFileSync(zip);
    await f(d, check);
    return { times: await sample(() => timed(() => f(d, () => {}))), bytes, sum: Number(sum) };
  }
  if (op === "extract") {
    const t = [];
    for (let i = 0, total = 0; i < 4 && total < 15; i++) {
      const d = path.join(work, "x" + i);
      fs.mkdirSync(d);
      const s = await timed(() => toDisk(f)(zip, d));
      if (i) { t.push(s); total += s; } // The first one is the warm-up.
      else for (const [, p] of walk(d)) check("", fs.readFileSync(p));
      await new Promise((ok) => setTimeout(ok, 3000));
    }
    return { times: t, bytes, sum: Number(sum) };
  }
  const load = () => walk(dir).map(([n, p]) => [n, fs.readFileSync(p)]);
  const files = load();
  let last;
  const times = await sample(async () => {
    last = undefined;
    fs.rmSync(out, { force: true });
    return timed(async () => { last = await f(op === "write" ? files : load()); if (op === "create") fs.writeFileSync(out, last); });
  });
  if (op === "write") fs.writeFileSync(out, last);
  return { times, zip_bytes: last.length };
}
const [mode, variant, op, set, corpus, work] = process.argv.slice(2);
const cases = [["read", readers], ["extract", readers], ["write", writers], ["create", writers]];
if (mode === "list") for (const [o, t] of cases) for (const [v, [mt]] of Object.entries(t)) console.log(JSON.stringify({ variant: v, mt, op: o }));
else {
  const r = await run(op, cases.find((c) => c[0] === op)[1][variant][1], set, corpus, work);
  console.log("\n@@" + JSON.stringify(r));
  process.exit(0);
}
