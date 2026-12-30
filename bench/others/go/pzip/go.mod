module pzip-bench

go 1.27

// pzip 0.2.2 fails with a newer klauspost/compress than its own 1.16.7, so it can't share ../go.mod.
require github.com/ybirader/pzip v0.2.2

require (
	github.com/klauspost/compress v1.16.7 // indirect
	golang.org/x/sync v0.3.0 // indirect
)
