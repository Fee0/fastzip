// The timing and checking rules of ../../harness/src/lib.rs, for .NET, with an untimed warm-up for the JIT compiler.
using System.Diagnostics;
using System.IO.Compression;
using System.IO.Hashing;
using System.Text.Json;
using Sharp = ICSharpCode.SharpZipLib.Zip;
using Compress = SharpCompress.Archives.Zip;

const int Level = 6;
int cores = Environment.ProcessorCount;

void Threads(int n, Action f) {
    if (n == 1) { f(); return; }
    var tasks = Enumerable.Range(0, n).Select(_ => Task.Factory.StartNew(f, TaskCreationOptions.LongRunning)).ToArray();
    Task.WaitAll(tasks);
}
Stream Open(byte[] d) => new MemoryStream(d, 0, d.Length, false, true);

// Each opens an archive once per thread and hands over its entries.
Unpack BuiltIn(int n) => (open, to) => {
    int next = -1;
    Threads(n, () => {
        var buf = new byte[64 << 10];
        using var z = new ZipArchive(open(), ZipArchiveMode.Read);
        for (int i; (i = Interlocked.Increment(ref next)) < z.Entries.Count;)
            if (!z.Entries[i].FullName.EndsWith('/')) using (var s = z.Entries[i].Open()) to(z.Entries[i].FullName, s, buf);
    });
};
Unpack SharpZip(int n) => (open, to) => {
    int next = -1;
    Threads(n, () => {
        var buf = new byte[64 << 10];
        using var z = new Sharp.ZipFile(open());
        for (int i; (i = Interlocked.Increment(ref next)) < z.Count;)
            if (z[i].IsFile) using (var s = z.GetInputStream(z[i])) to(z[i].Name, s, buf);
    });
};
Unpack SharpComp(int n) => (open, to) => {
    int next = -1;
    Threads(n, () => {
        var buf = new byte[64 << 10];
        using var z = Compress.ZipArchive.Open(open(), new SharpCompress.Readers.ReaderOptions());
        var es = z.Entries.ToList();
        for (int i; (i = Interlocked.Increment(ref next)) < es.Count;)
            if (!es[i].IsDirectory) using (var s = es[i].OpenEntryStream()) to(es[i].Key, s, buf);
    });
};
Action<string, string> ToDisk(Unpack u) => (zip, dir) => u(() => File.OpenRead(zip), (name, s, buf) => {
    var p = Path.Combine(dir, name);
    Directory.CreateDirectory(Path.GetDirectoryName(p));
    using var f = new FileStream(p, FileMode.Create, FileAccess.Write, FileShare.None, 1);
    for (int k; (k = s.Read(buf, 0, buf.Length)) > 0;) f.Write(buf, 0, k);
});
void PackBuiltIn(List<Item> files, Stream o) {
    using var z = new ZipArchive(o, ZipArchiveMode.Create, true);
    foreach (var f in files) { using var s = f.Open(); using var e = z.CreateEntry(f.Name, CompressionLevel.Optimal).Open(); s.CopyTo(e); }
}
void PackSharpZip(List<Item> files, Stream o) {
    using var z = new Sharp.ZipOutputStream(o) { IsStreamOwner = false };
    z.SetLevel(Level);
    foreach (var f in files) { using var s = f.Open(); z.PutNextEntry(new Sharp.ZipEntry(f.Name)); s.CopyTo(z); z.CloseEntry(); }
}
void PackSharpComp(List<Item> files, Stream o) {
    using var z = new SharpCompress.Writers.Zip.ZipWriter(o, new(SharpCompress.Common.CompressionType.Deflate, SharpCompress.Compressors.Deflate.CompressionLevel.Level6) { LeaveStreamOpen = true });
    foreach (var f in files) { using var s = f.Open(); z.Write(f.Name, s, (DateTime?)null); }
}
Action<string, List<Item>, string> File_(Action<List<Item>, Stream> pack) => (_, files, o) => { using var f = new FileStream(o, FileMode.Create, FileAccess.Write, FileShare.None, 1 << 20); pack(files, f); };

var cases = new List<Case> {
    new("dotnet:System.IO.Compression", false, "read", BuiltIn(1)),
    new("dotnet:System.IO.Compression+threads", true, "read", BuiltIn(cores)),
    new("dotnet:SharpZipLib", false, "read", SharpZip(1)),
    new("dotnet:SharpZipLib+threads", true, "read", SharpZip(cores)),
    new("dotnet:SharpCompress", false, "read", SharpComp(1)),
    new("dotnet:SharpCompress+threads", true, "read", SharpComp(cores)),
    new("dotnet:System.IO.Compression", false, "extract", (Action<string, string>)((z, d) => ZipFile.ExtractToDirectory(z, d))),
    new("dotnet:System.IO.Compression+threads", true, "extract", ToDisk(BuiltIn(cores))),
    new("dotnet:SharpZipLib", false, "extract", (Action<string, string>)((z, d) => new Sharp.FastZip().ExtractZip(z, d, null))),
    new("dotnet:SharpZipLib+threads", true, "extract", ToDisk(SharpZip(cores))),
    new("dotnet:SharpCompress", false, "extract", ToDisk(SharpComp(1))),
    new("dotnet:SharpCompress+threads", true, "extract", ToDisk(SharpComp(cores))),
    new("dotnet:PowerPlayZipper", true, "extract", (Action<string, string>)((z, d) => new PowerPlayZipper.Unzipper().UnzipAsync(z, d).GetAwaiter().GetResult())),
    new("dotnet:System.IO.Compression", false, "write", (Action<List<Item>, Stream>)PackBuiltIn),
    new("dotnet:SharpZipLib", false, "write", (Action<List<Item>, Stream>)PackSharpZip),
    new("dotnet:SharpCompress", false, "write", (Action<List<Item>, Stream>)PackSharpComp),
    new("dotnet:System.IO.Compression", false, "create", (Action<string, List<Item>, string>)((d, _, o) => ZipFile.CreateFromDirectory(d, o, CompressionLevel.Optimal, false))),
    new("dotnet:SharpZipLib", false, "create", File_(PackSharpZip)),
    new("dotnet:SharpCompress", false, "create", File_(PackSharpComp)),
};

if (args[0] == "list") {
    foreach (var c in cases) Console.WriteLine(JsonSerializer.Serialize(new { variant = c.Variant, mt = c.Mt, op = c.Op }));
    return;
}
var picked = cases.First(c => c.Variant == args[1] && c.Op == args[2]);
string zipPath = Path.Combine(args[4], args[3] + ".zip"), root = Path.Combine(args[4], args[3]), work = args[5], outZip = Path.Combine(work, "out.zip");
long bytes = 0, sum = 0;
void Check(string name, Stream s, byte[] buf) {
    var crc = new Crc32();
    long n = 0;
    for (int k; (k = s.Read(buf, 0, buf.Length)) > 0; n += k) crc.Append(buf.AsSpan(0, k));
    Interlocked.Add(ref bytes, n);
    Interlocked.Add(ref sum, crc.GetCurrentHashAsUInt32());
}
void Skip(string name, Stream s, byte[] buf) { while (s.Read(buf, 0, buf.Length) > 0) ; }
double Timed(Action f) { var t = Stopwatch.StartNew(); f(); return t.Elapsed.TotalSeconds; }
List<double> Sample(Action f, Action before) {
    for (double w = 0; w < 2;) { before(); w += Timed(f); }
    var t = new List<double>();
    while ((t.Count < 3 && !(t.Count == 2 && t.Sum() > 15)) || (t.Sum() < 1.5 && t.Count < 50)) { before(); t.Add(Timed(f)); }
    return t;
}
List<Item> Walk(string dir, bool load) => Directory.GetFiles(dir, "*", SearchOption.AllDirectories).Order(StringComparer.Ordinal).Select(p =>
    new Item(Path.GetRelativePath(dir, p).Replace('\\', '/'), p, load ? File.ReadAllBytes(p) : null)).ToList();
object result;
if (picked.Op == "read") {
    var d = File.ReadAllBytes(zipPath);
    var u = (Unpack)picked.F;
    u(() => Open(d), Check);
    result = new { times = Sample(() => u(() => Open(d), Skip), () => { }), bytes, sum };
} else if (picked.Op == "write") {
    var files = Walk(root, true);
    MemoryStream last = null;
    var t = Sample(() => { last = new MemoryStream(); ((Action<List<Item>, Stream>)picked.F)(files, last); }, () => last = null);
    using (var f = File.Create(outZip)) last.WriteTo(f);
    result = new { times = t, zip_bytes = last.Length };
} else if (picked.Op == "create") {
    Walk(root, true); // Warms the cache. Listing the files is part of the time, unless the library does it itself.
    bool lists = picked.Variant == "dotnet:System.IO.Compression";
    var t = Sample(() => ((Action<string, List<Item>, string>)picked.F)(root, lists ? null : Walk(root, false), outZip), () => File.Delete(outZip));
    result = new { times = t, zip_bytes = new FileInfo(outZip).Length };
} else {
    File.ReadAllBytes(zipPath);
    var t = new List<double>();
    for (int i = 0; i < 4 && t.Sum() < 15; i++) {
        if (i > 0) Thread.Sleep(3000);
        var d = Path.Combine(work, "x" + i);
        Directory.CreateDirectory(d);
        var s = Timed(() => ((Action<string, string>)picked.F)(zipPath, d));
        if (i > 0) t.Add(s); // The first one is the warm-up.
        else foreach (var f in Walk(d, false)) using (var x = f.Open()) Check("", x, new byte[64 << 10]);
    }
    result = new { times = t, bytes, sum };
}
Console.WriteLine("\n@@" + JsonSerializer.Serialize(result));
Environment.Exit(0);

record Item(string Name, string Path, byte[] Data) {
    public Stream Open() => Data != null ? new MemoryStream(Data, false) : File.OpenRead(Path);
}
record Case(string Variant, bool Mt, string Op, object F);
delegate void Entry(string name, Stream s, byte[] buf);
delegate void Unpack(Func<Stream> open, Entry to);
