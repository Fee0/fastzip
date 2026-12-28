# fastzip and pigz on Linux: bash linux.sh, with a copy of the repository and corpus in ~/fastzip-check.
cd ~/fastzip-check || exit 1
cargo build --release -q || exit 1
F=$PWD/target/release/fastzip; P=$PWD/pigz/pigz; T=$(mktemp -d)
ms() { local s=$(date +%s%N); "$@" > /dev/null || echo "FAILED: $*" >&2; echo $((($(date +%s%N) - s) / 1000)); }
median() { sort -n | sed -n "$((($1 + 1) / 2))p"; }
speed() { awk -v b="$1" -v us="$2" 'BEGIN { printf "%7.0f MB/s", b / us }'; }
N=9
echo "one 100 MB text file"
E=bench/corpus/enwik8/enwik8; B=$(stat -c %s $E)
if [ -x "$P" ]; then
  for l in 6 9; do echo "pigz -$l            $(speed $B $(for i in $(seq $N); do ms $P -k -$l -c $E; done | median $N))  $($P -c -$l $E | wc -c) bytes"; done
fi
for l in 7 9; do echo "fastzip -l $l       $(speed $B $(for i in $(seq $N); do ms $F c $E -l $l -o $T/e.zip --overwrite; done | median $N))  $(stat -c %s $T/e.zip) bytes"; done
for s in enwik8 silesia source logs tiny incompressible media; do
  B=$(find bench/corpus/$s -type f -printf '%s\n' | awk '{ s += $1 } END { print s }')
  line="$s zip $(speed $B $(for i in $(seq $N); do ms $F c bench/corpus/$s -o $T/$s.zip --overwrite; done | median $N))"
  for t in 2 4 6 8 16; do
    line="$line  unzip -t$t $(speed $B $(for i in $(seq $N); do rm -rf $T/o; ms $F x $T/$s.zip -d $T/o -t $t; done | median $N))"
  done
  diff -r bench/corpus/$s $T/o/$s > /dev/null || line="$line  CONTENT DIFFERS"
  echo "$line"
done
rm -rf $T
