#!/bin/bash
# Compares `sort` and `sort_by` on one core with Rust's sort_unstable, for many sizes and
# orders: bash bench/sorts/run.sh [part of a name] [size]
# In ns for each item, then how many times as fast as Rust. Another compiler: CLAUDIUM=path
# Both take turns three times, and the shortest time counts: other programs and the clock
# of the CPU change from second to second.
set -e
here=$(cd "$(dirname "$0")" && pwd)
compiler=$(realpath "${CLAUDIUM:-$here/../../target/release/claudium}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
"$compiler" build --release --out cl "$here/sorts.cld"
rustc --edition 2021 -O -C target-cpu=native -C codegen-units=1 -Awarnings -o rs "$here/sorts.rs"
for _ in 1 2 3; do
    CLAUDIUM_CPU_SCORE=10 ./cl "$@" >> claudium
    ./rs "$@" >> rust
done
awk -F'\t' '
    { k = $1 "\t" $2; at = FILENAME k; if (!(at in best) || $3 < best[at]) best[at] = $3; all[k] = 1 }
    END { for (k in all) { split(k, a, "\t"); c = best["claudium" k]; r = best["rust" k]
        printf "%-18s %8d %8.2f %8.2f %6.2fx\n", a[1], a[2], c, r, r / c } }' rust claudium | sort -k1,2 -k3n
