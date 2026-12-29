# fastzip-cli

Fast, parallel zip and unzip on the command line, in pure Rust.

```sh
cargo install --locked fastzip-cli
```

```sh
fastzip compress my-folder                      # writes my-folder.zip
fastzip compress src docs -o backup.zip -l 9    # smallest size
fastzip extract backup.zip -d restored
fastzip list backup.zip
fastzip test backup.zip                         # checks for damage
```

Existing files are never replaced unless you pass `--overwrite`. See `fastzip help` for all options.

[Benchmarks, library and desktop app](https://github.com/Fee0/fastzip)
