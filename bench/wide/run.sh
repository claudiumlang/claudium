#!/bin/bash
# Compares many library functions and small programs with Rust's: bash bench/wide/run.sh [part of a name]
# Below 1.00x Claudium is slower. Another compiler: CLAUDIUM=path bash bench/wide/run.sh
set -e
here=$(cd "$(dirname "$0")" && pwd)
compiler=$(realpath "${CLAUDIUM:-$here/../../target/release/claudium}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
for n in lists texts programs; do
    "$compiler" build --release --out $n-cl "$here/$n.cld" &
    rustc --edition 2021 -O -C target-cpu=native -C codegen-units=1 -Awarnings -o $n-rs "$here/$n.rs"
    wait $!
    # Some of the programs print, so their times are on the other channel.
    out=1
    if [ $n = programs ]; then out=2; fi
    for i in 1 2; do
        ./$n-rs "$1" 2> times.2 > times.1; cat times.$out >> rust
        ./$n-cl "$1" 2> times.2 > times.1; cat times.$out >> claudium
    done
done
awk -F'\t' '
    FNR == NR { said[$1] = $3; if (!($1 in r) || $2 + 0 < r[$1]) r[$1] = $2 + 0; next }
    { if (!($1 in c) || $2 + 0 < c[$1]) c[$1] = $2 + 0 }
    $1 in said && said[$1] != $3 { print "WRONG: " $1 " gives " $3 ", in Rust " said[$1]; bad = 1 }
    END { for (n in c) if (n in r) printf "%6.2fx  %-28s %10.1f us, Rust %10.1f us\n", r[n] / (c[n] > 0 ? c[n] : 0.01), n, c[n], r[n] }
' rust claudium | sort -n
