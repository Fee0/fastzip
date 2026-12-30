# Run on Linux: bash run.sh [seconds]. TARGETS picks some of the targets, JOBS sets the processes for each, NIGHTLY another toolchain than "nightly".
cd "$(dirname "$0")"
ROOT=$(cd ../.. && pwd)
NIGHTLY=${NIGHTLY:-nightly}
TARGETS=${TARGETS:-parse index roundtrip split compressor}
cargo +$NIGHTLY build --release --manifest-path $ROOT/Cargo.toml 2>&1 | tail -1
mkdir -p corpus/parse corpus/index corpus/roundtrip corpus/split corpus/compressor seed && cd seed
printf hello > a; printf '' > b; mkdir -p d/e; seq 1 300 > d/e/c; ln -sf ../a d/link
$ROOT/target/release/fastzip c a b d -o ../corpus/parse/own.zip --overwrite
$ROOT/target/release/fastzip c a b d -l 0 -o ../corpus/parse/stored.zip --overwrite
python3 - <<'P'
import zipfile
z=zipfile.ZipFile('../corpus/parse/py.zip','w',zipfile.ZIP_DEFLATED); z.write('d/e/c'); z.writestr('x/',''); z.close()
z=zipfile.ZipFile('../corpus/parse/zip64.zip','w',zipfile.ZIP_DEFLATED)
with z.open('big','w',force_zip64=True) as f: f.write(b'abc'*50)
z.close()
class S:
    def __init__(s): s.b=b''
    def write(s,d): s.b+=d; return len(d)
    def flush(s): pass
s=S(); z=zipfile.ZipFile(s,'w',zipfile.ZIP_DEFLATED); z.writestr('q',b'abc'*50); z.close(); open('../corpus/parse/descriptor.zip','wb').write(s.b)
P
cd ..
F="--fuzz-dir ."
cargo +$NIGHTLY fuzz build $F || exit 1
for t in $TARGETS; do cargo +$NIGHTLY fuzz run $F $t -- -fork=${JOBS:-4} -max_total_time=${1:-480} -rss_limit_mb=3000 -timeout=60 $([ $t = parse ] && echo -max_len=4096) > $t.log 2>&1 & done; wait
for t in $TARGETS; do echo "== $t"; grep -E "panicked|SUMMARY|ERROR|crash-|oom-|timeout-" $t.log | sort | uniq -c | head -8; grep -E "^#[0-9]+: cov" $t.log | tail -1; done
! find artifacts -type f | grep .
