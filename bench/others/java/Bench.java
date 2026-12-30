// The timing and checking rules of ../../harness/src/lib.rs, for Java, with an untimed warm-up for the JIT compiler.
import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.*;
import java.util.stream.*;
import java.util.zip.*;
import org.apache.commons.compress.archivers.zip.*;

public class Bench {
    static final int LEVEL = 6, CORES = Runtime.getRuntime().availableProcessors();

    record Item(String name, Path path, byte[] data) {
        InputStream open() {
            try {
                return data != null ? new ByteArrayInputStream(data) : Files.newInputStream(path);
            } catch (IOException e) {
                throw new UncheckedIOException(e);
            }
        }
    }

    static class Sink {
        final AtomicLong bytes = new AtomicLong(), sum = new AtomicLong();
        final boolean check;
        Sink(boolean check) { this.check = check; }
        void drain(InputStream in, byte[] buf) throws IOException {
            CRC32 crc = new CRC32();
            long n = 0;
            for (int k; (k = in.read(buf)) > 0; n += k) if (check) crc.update(buf, 0, k);
            in.close();
            bytes.addAndGet(n);
            sum.addAndGet(crc.getValue());
        }
    }

    interface Unpack { void run(Path zip, Entries to) throws Exception; }
    interface Entries { void entry(String name, InputStream in, byte[] buf) throws Exception; }
    interface Pack { void run(List<Item> files, OutputStream out) throws Exception; }
    interface Extract { void run(Path zip, Path dir) throws Exception; }
    interface Create { void run(Path dir, List<Item> files, Path out) throws Exception; }
    interface Body { void run() throws Exception; }
    record Case(String variant, boolean mt, String op, Object f) {}

    static void threads(int n, Body b) throws Exception {
        ExecutorService pool = Executors.newFixedThreadPool(n);
        List<Future<?>> all = new ArrayList<>();
        for (int i = 0; i < n; i++) all.add(pool.submit(() -> { b.run(); return null; }));
        for (Future<?> f : all) f.get();
        pool.shutdown();
    }

    static Unpack jdk(int n) {
        return (zip, to) -> {
            AtomicInteger next = new AtomicInteger();
            threads(n, () -> {
                byte[] buf = new byte[64 << 10];
                try (java.util.zip.ZipFile z = new java.util.zip.ZipFile(zip.toFile())) {
                    List<? extends ZipEntry> es = Collections.list(z.entries());
                    for (int i; (i = next.getAndIncrement()) < es.size(); )
                        if (!es.get(i).isDirectory()) to.entry(es.get(i).getName(), z.getInputStream(es.get(i)), buf);
                }
            });
        };
    }

    static Unpack commons(int n) {
        return (zip, to) -> {
            AtomicInteger next = new AtomicInteger();
            threads(n, () -> {
                byte[] buf = new byte[64 << 10];
                try (var z = org.apache.commons.compress.archivers.zip.ZipFile.builder().setPath(zip).get()) {
                    List<ZipArchiveEntry> es = Collections.list(z.getEntries());
                    for (int i; (i = next.getAndIncrement()) < es.size(); )
                        if (!es.get(i).isDirectory()) to.entry(es.get(i).getName(), z.getInputStream(es.get(i)), buf);
                }
            });
        };
    }

    static void zip4j(Path zip, Entries to) throws Exception {
        byte[] buf = new byte[64 << 10];
        try (var z = new net.lingala.zip4j.ZipFile(zip.toFile())) {
            for (var h : z.getFileHeaders()) if (!h.isDirectory()) to.entry(h.getFileName(), z.getInputStream(h), buf);
        }
    }

    static Extract toDisk(Unpack u) {
        return (zip, dir) -> {
            Set<Path> made = ConcurrentHashMap.newKeySet();
            u.run(zip, (name, in, buf) -> {
                Path p = dir.resolve(name);
                if (!made.contains(p.getParent())) {
                    Files.createDirectories(p.getParent());
                    made.add(p.getParent());
                }
                try (in; OutputStream out = Files.newOutputStream(p)) {
                    for (int k; (k = in.read(buf)) > 0; ) out.write(buf, 0, k);
                }
            });
        };
    }

    static void packJdk(List<Item> files, OutputStream out) throws Exception {
        try (ZipOutputStream z = new ZipOutputStream(out)) {
            z.setLevel(LEVEL);
            for (Item f : files) {
                z.putNextEntry(new ZipEntry(f.name));
                try (InputStream in = f.open()) { in.transferTo(z); }
                z.closeEntry();
            }
        }
    }

    static void packCommons(List<Item> files, OutputStream out) throws Exception {
        try (ZipArchiveOutputStream z = new ZipArchiveOutputStream(out)) {
            z.setLevel(LEVEL);
            for (Item f : files) {
                z.putArchiveEntry(new ZipArchiveEntry(f.name));
                try (InputStream in = f.open()) { in.transferTo(z); }
                z.closeArchiveEntry();
            }
        }
    }

    static void packCommonsParallel(List<Item> files, OutputStream out) throws Exception {
        ParallelScatterZipCreator p = new ParallelScatterZipCreator(Executors.newFixedThreadPool(CORES),
            new org.apache.commons.compress.parallel.ScatterGatherBackingStoreSupplier() {
                public org.apache.commons.compress.parallel.ScatterGatherBackingStore get() throws IOException {
                    return new org.apache.commons.compress.parallel.FileBasedScatterGatherBackingStore(File.createTempFile("bench", null));
                }
            }, LEVEL);
        for (Item f : files) {
            ZipArchiveEntry e = new ZipArchiveEntry(f.name);
            e.setMethod(ZipEntry.DEFLATED);
            p.addArchiveEntry(e, f::open);
        }
        try (ZipArchiveOutputStream z = new ZipArchiveOutputStream(out)) { p.writeTo(z); }
    }

    static void packZip4j(List<Item> files, OutputStream out) throws Exception {
        try (var z = new net.lingala.zip4j.io.outputstream.ZipOutputStream(out)) {
            byte[] buf = new byte[64 << 10];
            for (Item f : files) {
                var p = new net.lingala.zip4j.model.ZipParameters();
                p.setCompressionLevel(net.lingala.zip4j.model.enums.CompressionLevel.NORMAL);
                p.setFileNameInZip(f.name);
                z.putNextEntry(p);
                try (InputStream in = f.open()) { for (int k; (k = in.read(buf)) > 0; ) z.write(buf, 0, k); }
                z.closeEntry();
            }
        }
    }

    static void both(List<Case> v, String variant, boolean mt, Pack p) {
        v.add(new Case(variant, mt, "write", p));
        v.add(new Case(variant, mt, "create", (Create) (dir, files, out) -> p.run(files, new BufferedOutputStream(Files.newOutputStream(out), 1 << 20))));
    }

    static List<Case> cases() {
        List<Case> v = new ArrayList<>();
        Object[][] unpack = {
            {"java:java.util.zip", false, jdk(1)}, {"java:java.util.zip+threads", true, jdk(CORES)},
            {"java:commons-compress", false, commons(1)}, {"java:commons-compress+threads", true, commons(CORES)},
            {"java:zip4j", false, (Unpack) Bench::zip4j}};
        for (Object[] u : unpack) {
            v.add(new Case((String) u[0], (boolean) u[1], "read", u[2]));
            Extract own = (zip, dir) -> { try (var z = new net.lingala.zip4j.ZipFile(zip.toFile())) { z.extractAll(dir.toString()); } };
            v.add(new Case((String) u[0], (boolean) u[1], "extract", u[0].equals("java:zip4j") ? own : toDisk((Unpack) u[2])));
        }
        both(v, "java:java.util.zip", false, Bench::packJdk);
        both(v, "java:commons-compress", false, Bench::packCommons);
        both(v, "java:commons-compress[parallel]", true, Bench::packCommonsParallel);
        both(v, "java:zip4j", false, Bench::packZip4j);
        return v;
    }

    static List<Item> walk(Path root, boolean load) throws IOException {
        try (Stream<Path> s = Files.walk(root)) {
            List<Item> v = new ArrayList<>();
            for (Path p : (Iterable<Path>) s.filter(Files::isRegularFile).sorted()::iterator) {
                v.add(new Item(root.relativize(p).toString().replace('\\', '/'), p, load ? Files.readAllBytes(p) : null));
            }
            return v;
        }
    }

    static double timed(Body b) throws Exception {
        long t = System.nanoTime();
        b.run();
        return (System.nanoTime() - t) / 1e9;
    }

    static List<Double> sample(Body b, Body before) throws Exception {
        double total = 0;
        while (total < 2) { before.run(); total += timed(b); }
        List<Double> t = new ArrayList<>();
        total = 0;
        while ((t.size() < 3 && !(t.size() == 2 && total > 15)) || (total < 1.5 && t.size() < 50)) {
            before.run();
            t.add(timed(b));
            total += t.getLast();
        }
        return t;
    }

    public static void main(String[] a) throws Exception {
        for (Case c : cases()) {
            if (a[0].equals("list")) {
                System.out.printf("{\"variant\":\"%s\",\"mt\":%b,\"op\":\"%s\"}%n", c.variant, c.mt, c.op);
            } else if (c.variant.equals(a[1]) && c.op.equals(a[2])) {
                Path zip = Path.of(a[4], a[3] + ".zip"), dir = Path.of(a[4], a[3]), work = Path.of(a[5]), out = work.resolve("out.zip");
                System.out.println("\n@@" + run(c, zip, dir, work, out));
                System.exit(0);
            }
        }
    }

    static String run(Case c, Path zip, Path dir, Path work, Path out) throws Exception {
        switch (c.op) {
            case "read": {
                Unpack u = (Unpack) c.f;
                Files.readAllBytes(zip);
                Sink k = new Sink(true);
                u.run(zip, (n, in, buf) -> k.drain(in, buf));
                Sink s = new Sink(false);
                List<Double> t = sample(() -> u.run(zip, (n, in, buf) -> s.drain(in, buf)), () -> {});
                return "{\"times\":" + t + ",\"bytes\":" + k.bytes + ",\"sum\":" + k.sum + "}";
            }
            case "write": {
                List<Item> files = walk(dir, true);
                ByteArrayOutputStream[] last = {null};
                List<Double> t = sample(() -> { last[0] = new ByteArrayOutputStream(1 << 20); ((Pack) c.f).run(files, last[0]); }, () -> last[0] = null);
                try (OutputStream o = Files.newOutputStream(out)) { last[0].writeTo(o); }
                return "{\"times\":" + t + ",\"zip_bytes\":" + last[0].size() + "}";
            }
            case "create": {
                walk(dir, true); // Warms the cache. Listing the files is part of the time.
                List<Double> t = sample(() -> ((Create) c.f).run(dir, walk(dir, false), out), () -> Files.deleteIfExists(out));
                return "{\"times\":" + t + ",\"zip_bytes\":" + Files.size(out) + "}";
            }
            default: {
                Files.readAllBytes(zip);
                List<Double> t = new ArrayList<>();
                Sink k = new Sink(true);
                double total = 0;
                for (int i = 0; i < 4 && total < 15; i++) {
                    if (i > 0) Thread.sleep(3000);
                    Path d = Files.createDirectory(work.resolve("x" + i));
                    double s = timed(() -> ((Extract) c.f).run(zip, d));
                    if (i > 0) { t.add(s); total += s; } // The first one is the warm-up.
                    else for (Item f : walk(d, false)) k.drain(f.open(), new byte[64 << 10]);
                }
                return "{\"times\":" + t + ",\"bytes\":" + k.bytes + ",\"sum\":" + k.sum + "}";
            }
        }
    }
}
