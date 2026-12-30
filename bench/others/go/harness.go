// The timing and checking rules of ../../harness/src/lib.rs, for Go.
package main

import (
	"encoding/json"
	"fmt"
	"hash/crc32"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync/atomic"
	"time"
)

type file struct {
	name, path string
	data       []byte
}

// sink receives decompressed entries. It hashes only during the untimed check run.
type sink struct {
	bytes, sum atomic.Uint64
	check      bool
}

type entrySink struct {
	s   *sink
	n   uint64
	crc uint32
}

func (e *entrySink) Write(d []byte) (int, error) {
	e.n += uint64(len(d))
	if e.s.check {
		e.crc = crc32.Update(e.crc, crc32.IEEETable, d)
	}
	return len(d), nil
}

func (s *sink) drain(r io.Reader, buf []byte) {
	e := &entrySink{s: s}
	_, err := io.CopyBuffer(e, struct{ io.Reader }{r}, buf)
	must(err)
	s.bytes.Add(e.n)
	s.sum.Add(uint64(e.crc))
}

type op struct {
	variant string
	mt      bool
	name    string
	read    func(data []byte, s *sink)
	write   func(files []file) []byte
	extract func(zip, dir string)
	create  func(dir string, files []file, out string)
	lists   bool // The library lists the files itself; otherwise that is part of the time here.
}

func must(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, "error:", err)
		os.Exit(1)
	}
}

func get[T any](v T, err error) T {
	must(err)
	return v
}

func walk(root, dir string, out *[]file) {
	es := get(os.ReadDir(dir))
	sort.Slice(es, func(i, j int) bool { return es[i].Name() < es[j].Name() })
	for _, e := range es {
		p := filepath.Join(dir, e.Name())
		if e.IsDir() {
			walk(root, p, out)
		} else {
			*out = append(*out, file{name: strings.ReplaceAll(get(filepath.Rel(root, p)), "\\", "/"), path: p})
		}
	}
}

func sample(f func() time.Duration) []float64 {
	var t []float64
	total := 0.0
	for (len(t) < 3 && !(len(t) == 2 && total > 15)) || (total < 1.5 && len(t) < 50) {
		d := f().Seconds()
		total += d
		t = append(t, d)
	}
	return t
}

func run(o op, set, corpus, work string) map[string]any {
	zip, dir, out := filepath.Join(corpus, set+".zip"), filepath.Join(corpus, set), filepath.Join(work, "out.zip")
	switch o.name {
	case "read":
		data := get(os.ReadFile(zip))
		c := &sink{check: true}
		o.read(data, c)
		t := sample(func() time.Duration {
			s := &sink{}
			t := time.Now()
			o.read(data, s)
			return time.Since(t)
		})
		return map[string]any{"times": t, "bytes": c.bytes.Load(), "sum": c.sum.Load()}
	case "write":
		var files []file
		walk(dir, dir, &files)
		for i := range files {
			files[i].data = get(os.ReadFile(files[i].path))
		}
		var last []byte
		t := sample(func() time.Duration {
			last = nil
			t := time.Now()
			last = o.write(files)
			return time.Since(t)
		})
		must(os.WriteFile(out, last, 0o644))
		return map[string]any{"times": t, "zip_bytes": len(last)}
	case "extract":
		get(os.ReadFile(zip))
		var times []float64
		total := 0.0
		c := &sink{check: true}
		for len(times) < 3 && total < 15 {
			if len(times) > 0 {
				time.Sleep(3 * time.Second)
			}
			d := filepath.Join(work, fmt.Sprintf("x%d", len(times)+1))
			must(os.MkdirAll(d, 0o755))
			t := time.Now()
			o.extract(zip, d)
			times = append(times, time.Since(t).Seconds())
			total += times[len(times)-1]
			if len(times) == 1 {
				var files []file
				walk(d, d, &files)
				for _, f := range files {
					b := get(os.ReadFile(f.path))
					c.bytes.Add(uint64(len(b)))
					c.sum.Add(uint64(crc32.ChecksumIEEE(b)))
				}
			}
		}
		return map[string]any{"times": times, "bytes": c.bytes.Load(), "sum": c.sum.Load()}
	default:
		var files []file
		walk(dir, dir, &files)
		for _, f := range files {
			get(os.ReadFile(f.path))
		}
		t := sample(func() time.Duration {
			os.Remove(out)
			t := time.Now()
			var files []file
			if !o.lists {
				walk(dir, dir, &files)
			}
			o.create(dir, files, out)
			return time.Since(t)
		})
		return map[string]any{"times": t, "zip_bytes": get(os.Stat(out)).Size()}
	}
}

func main() {
	a := os.Args
	for _, o := range ops() {
		if a[1] == "list" {
			fmt.Printf("{\"variant\":%q,\"mt\":%v,\"op\":%q}\n", o.variant, o.mt, o.name)
		} else if o.variant == a[2] && o.name == a[3] {
			fmt.Printf("\n@@%s\n", get(json.Marshal(run(o, a[4], a[5], a[6]))))
			return
		}
	}
	if a[1] != "list" {
		must(fmt.Errorf("no such case"))
	}
}
