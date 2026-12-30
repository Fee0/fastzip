#!/usr/bin/env bash
# Fetches the libraries for the other languages and builds their adapters. Windows, in Git Bash.
# Needs Visual Studio (C++), Rust, Java, Node.js and Python. The rest goes into ../target/other; nothing is installed.
set -e
cd "$(dirname "$0")"
here="$PWD"; bench="$(cd .. && pwd)"; o="$bench/target/other"
mkdir -p "$o"/{java,node} "$bench/target/release"
get() { [ -e "$2" ] || curl -sfL "$1" -o "$2"; }

echo "C libraries"
[ -d "$o/vcpkg" ] || git clone -q https://github.com/microsoft/vcpkg "$o/vcpkg"
git -C "$o/vcpkg" checkout -q 9533fbaf585901c1614020b8e7e283b510f6ce3d
[ -e "$o/vcpkg/vcpkg.exe" ] || "$o/vcpkg/bootstrap-vcpkg.bat" -disableMetrics
t=x64-windows-static-md
"$o/vcpkg/vcpkg.exe" install --disable-metrics --x-install-root="$(cygpath -m "$o/c")" --triplet $t --host-triplet $t \
  isal libdeflate 'minizip-ng[core,zlib]' 'libzip[core]' 'libarchive[core]' miniz
for a in codecs libzip minizip-ng libarchive miniz; do (cd c/$a && CARGO_TARGET_DIR="$bench/target" cargo build --release); done

echo "Go"
get https://go.dev/dl/go1.27.5.windows-amd64.zip "$o/go.zip"
[ -d "$o/go" ] || python -m zipfile -e "$(cygpath -m "$o/go.zip")" "$(cygpath -m "$o")"
export GOPATH="$(cygpath -m "$o/gopath")" GOFLAGS=-modcacherw
cp go/harness.go go/pzip/
(cd go && "$o/go/bin/go" build -o ../../target/release/bench-go.exe .)
(cd go/pzip && "$o/go/bin/go" build -o ../../../target/release/bench-pzip.exe .)

echo "Java"
m=https://repo1.maven.org/maven2
for j in org/apache/commons/commons-compress/1.28.0/commons-compress-1.28.0 net/lingala/zip4j/zip4j/2.12.0/zip4j-2.12.0 \
  commons-io/commons-io/2.20.0/commons-io-2.20.0 org/apache/commons/commons-lang3/3.18.0/commons-lang3-3.18.0 commons-codec/commons-codec/1.19.0/commons-codec-1.19.0; do
  get $m/$j.jar "$o/java/$(basename $j).jar"
done
javac -cp "$(cygpath -m "$o/java")/*" -d ../target/others-java java/Bench.java

echo ".NET"
get https://dot.net/v1/dotnet-install.ps1 "$o/dotnet-install.ps1"
[ -d "$o/dotnet/sdk/11.0.101" ] || powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$o/dotnet-install.ps1")" -Version 11.0.101 -InstallDir "$(cygpath -w "$o/dotnet")" -NoPath
export DOTNET_ROOT="$o/dotnet" DOTNET_CLI_TELEMETRY_OPTOUT=1 NUGET_PACKAGES="$(cygpath -w "$o/nuget")"
(cd dotnet && "$o/dotnet/dotnet.exe" build -c Release -v q)

echo "Python and Node.js"
[ -d "$o/python" ] || python -m venv "$(cygpath -m "$o/python")"
"$o/python/Scripts/python" -m pip -q install isal==1.9.1 zipfile-isal==0.0.3.3
(cd "$o/node" && npm i --silent --ignore-scripts fflate@0.8.4 jszip@3.10.2 adm-zip@0.7.2 yauzl@3.4.0 yazl@3.3.1)
