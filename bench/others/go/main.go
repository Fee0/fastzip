// archive/zip and klauspost's faster version of it, one thread or one goroutine per core,
// and the parallel library saracen/fastzip through its own functions.
package main

import (
	stdzip "archive/zip"
	"bytes"
	stdflate "compress/flate"
	"context"
	"hash/crc32"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"runtime"
	"sync"
	"sync/atomic"

	"github.com/klauspost/compress/flate"
	kpzip "github.com/klauspost/compress/zip"
	"github.com/saracen/fastzip"
)

const level = 6

func each(n, workers int, f func(i int, buf []byte)) {
	var next atomic.Int64
	var wg sync.WaitGroup
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			buf := make([]byte, 64<<10)
			for i := int(next.Add(1)) - 1; i < n; i = int(next.Add(1)) - 1 {
				f(i, buf)
			}
		}()
	}
	wg.Wait()
}

func readStd(workers int) func([]byte, *sink) {
	return func(d []byte, s *sink) {
		z := get(stdzip.NewReader(bytes.NewReader(d), int64(len(d))))
		each(len(z.File), workers, func(i int, buf []byte) {
			r := get(z.File[i].Open())
			s.drain(r, buf)
			must(r.Close())
		})
	}
}

func readKp(workers int) func([]byte, *sink) {
	return func(d []byte, s *sink) {
		z := get(kpzip.NewReader(bytes.NewReader(d), int64(len(d))))
		each(len(z.File), workers, func(i int, buf []byte) {
			r := get(z.File[i].Open())
			s.drain(r, buf)
			must(r.Close())
		})
	}
}

func extractEntry(dir, name string, isDir bool, open func() (io.ReadCloser, error), buf []byte) {
	p := filepath.Join(dir, filepath.FromSlash(name))
	if isDir {
		must(os.MkdirAll(p, 0o755))
		return
	}
	must(os.MkdirAll(filepath.Dir(p), 0o755))
	r := get(open())
	w := get(os.Create(p))
	get(io.CopyBuffer(struct{ io.Writer }{w}, struct{ io.Reader }{r}, buf))
	must(r.Close())
	must(w.Close())
}

func extractStd(workers int) func(string, string) {
	return func(zip, dir string) {
		z := get(stdzip.OpenReader(zip))
		defer z.Close()
		each(len(z.File), workers, func(i int, buf []byte) {
			f := z.File[i]
			extractEntry(dir, f.Name, f.FileInfo().IsDir(), f.Open, buf)
		})
	}
}

func extractKp(workers int) func(string, string) {
	return func(zip, dir string) {
		z := get(kpzip.OpenReader(zip))
		defer z.Close()
		each(len(z.File), workers, func(i int, buf []byte) {
			f := z.File[i]
			extractEntry(dir, f.Name, f.FileInfo().IsDir(), f.Open, buf)
		})
	}
}

func content(f file) io.ReadCloser {
	if f.data != nil {
		return io.NopCloser(bytes.NewReader(f.data))
	}
	return get(os.Open(f.path))
}

func packStd(files []file, out io.Writer) {
	z := stdzip.NewWriter(out)
	z.RegisterCompressor(stdzip.Deflate, func(w io.Writer) (io.WriteCloser, error) { return stdflate.NewWriter(w, level) })
	for _, f := range files {
		r := content(f)
		get(io.Copy(get(z.Create(f.name)), r))
		r.Close()
	}
	must(z.Close())
}

func packKp(files []file, out io.Writer) {
	z := kpzip.NewWriter(out)
	z.RegisterCompressor(kpzip.Deflate, func(w io.Writer) (io.WriteCloser, error) { return flate.NewWriter(w, level) })
	for _, f := range files {
		r := content(f)
		get(io.Copy(get(z.Create(f.name)), r))
		r.Close()
	}
	must(z.Close())
}

type resetter interface {
	io.WriteCloser
	Reset(io.Writer)
}

// packAll compresses each file on its own goroutine and adds the results in order.
func packAll(files []file, out io.Writer, deflate func() resetter) {
	type packed struct {
		data []byte
		crc  uint32
		size uint64
	}
	done := make([]chan packed, len(files))
	for i := range done {
		done[i] = make(chan packed, 1)
	}
	pool := sync.Pool{New: func() any { return deflate() }}
	go each(len(files), runtime.GOMAXPROCS(0), func(i int, _ []byte) {
		d := files[i].data
		if d == nil {
			d = get(os.ReadFile(files[i].path))
		}
		var b bytes.Buffer
		w := pool.Get().(resetter)
		w.Reset(&b)
		get(w.Write(d))
		must(w.Close())
		pool.Put(w)
		done[i] <- packed{b.Bytes(), crc32.ChecksumIEEE(d), uint64(len(d))}
	})
	z := stdzip.NewWriter(out)
	for i, f := range files {
		p := <-done[i]
		h := &stdzip.FileHeader{Name: f.name, Method: stdzip.Deflate, CRC32: p.crc, CompressedSize64: uint64(len(p.data)), UncompressedSize64: p.size}
		get(get(z.CreateRaw(h)).Write(p.data))
	}
	must(z.Close())
}

func newStd() resetter { return get(stdflate.NewWriter(io.Discard, level)) }
func newKp() resetter  { return get(flate.NewWriter(io.Discard, level)) }

func both(variant string, mt bool, pack func([]file, io.Writer)) []op {
	return []op{
		{variant: variant, mt: mt, name: "write", write: func(files []file) []byte {
			var b bytes.Buffer
			pack(files, &b)
			return b.Bytes()
		}},
		{variant: variant, mt: mt, name: "create", create: func(_ string, files []file, out string) {
			w := get(os.Create(out))
			pack(files, w)
			must(w.Close())
		}},
	}
}

func saracenExtract(workers int) func(string, string) {
	return func(zip, dir string) {
		e := get(fastzip.NewExtractor(zip, dir, fastzip.WithExtractorConcurrency(workers)))
		must(e.Extract(context.Background()))
		must(e.Close())
	}
}

func saracenCreate(workers int) func(string, []file, string) {
	return func(dir string, _ []file, out string) {
		w := get(os.Create(out))
		a := get(fastzip.NewArchiver(w, dir, fastzip.WithArchiverConcurrency(workers)))
		a.RegisterCompressor(stdzip.Deflate, fastzip.FlateCompressor(level))
		files := map[string]os.FileInfo{}
		must(filepath.WalkDir(dir, func(p string, d fs.DirEntry, err error) error {
			must(err)
			files[p] = get(d.Info())
			return nil
		}))
		must(a.Archive(context.Background(), files))
		must(a.Close())
		must(w.Close())
	}
}

func ops() []op {
	all := runtime.GOMAXPROCS(0)
	v := []op{
		{variant: "go:archive/zip", name: "read", read: readStd(1)},
		{variant: "go:archive/zip+goroutines", mt: true, name: "read", read: readStd(all)},
		{variant: "go:klauspost/zip", name: "read", read: readKp(1)},
		{variant: "go:klauspost/zip+goroutines", mt: true, name: "read", read: readKp(all)},
		{variant: "go:archive/zip", name: "extract", extract: extractStd(1)},
		{variant: "go:archive/zip+goroutines", mt: true, name: "extract", extract: extractStd(all)},
		{variant: "go:klauspost/zip", name: "extract", extract: extractKp(1)},
		{variant: "go:klauspost/zip+goroutines", mt: true, name: "extract", extract: extractKp(all)},
		{variant: "go:saracen/fastzip[1]", name: "extract", extract: saracenExtract(1)},
		{variant: "go:saracen/fastzip", mt: true, name: "extract", extract: saracenExtract(all)},
		{variant: "go:saracen/fastzip[1]", name: "create", lists: true, create: saracenCreate(1)},
		{variant: "go:saracen/fastzip", mt: true, name: "create", lists: true, create: saracenCreate(all)},
	}
	v = append(v, both("go:archive/zip", false, packStd)...)
	v = append(v, both("go:klauspost/zip", false, packKp)...)
	v = append(v, both("go:archive/zip+goroutines", true, func(f []file, w io.Writer) { packAll(f, w, newStd) })...)
	return append(v, both("go:klauspost/zip+goroutines", true, func(f []file, w io.Writer) { packAll(f, w, newKp) })...)
}
