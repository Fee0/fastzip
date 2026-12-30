// pzip through its own functions. build.sh copies ../harness.go here.
package main

import (
	"context"
	"os"

	"github.com/ybirader/pzip"
)

func ops() []op {
	return []op{
		{variant: "go:pzip", mt: true, name: "extract", extract: func(zip, dir string) {
			e := get(pzip.NewExtractor(dir))
			must(e.Extract(context.Background(), zip))
			must(e.Close())
		}},
		{variant: "go:pzip", mt: true, name: "create", lists: true, create: func(dir string, _ []file, out string) {
			w := get(os.Create(out))
			a := get(pzip.NewArchiver(w))
			must(a.Archive(context.Background(), []string{dir}))
			must(a.Close())
			must(w.Close())
		}},
	}
}
