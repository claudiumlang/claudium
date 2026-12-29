#!/bin/bash
# Runs the programs for `windows` (in Git's bash) or `linux-arm64` and compares what they
# print and how they end with what is expected.
cd "$(dirname "$0")" || exit 1
here=$PWD; target=$1; good=0; bad=0; work=$(mktemp -d)
uname -a
for exe in "bin/$target"/*/*; do
    case $exe in *.dll | *.lib | *.so) continue ;; esac
    name=$(basename "$exe" .exe); kind=$(basename "$(dirname "$exe")")
    unset CLAUDIUM_CPU_SCORE
    [ "$name" = crew_forced ] && export CLAUDIUM_CPU_SCORE=1000
    mkdir -p "$work/$name-$kind"
    (cd "$work/$name-$kind" && ulimit -c 0 2>/dev/null; cd "$work/$name-$kind" && timeout 60 "$here/$exe" one "two words" >"$work/out" 2>"$work/err" </dev/null) 2>/dev/null
    code=$?
    want=$(cat "want/$target/$name.exit")
    ok=yes
    cmp -s "$work/out" "want/$target/$name.out" || ok="printed something else"
    while IFS= read -r line; do
        grep -qF -- "$line" "$work/err" || ok="its errors lack: $line"
    done <"want/$target/$name.err"
    [ "$code" = "$want" ] || ok="ended with $code, not $want"
    case $name in crew*) echo "$name ($kind): $(tr '\n' ';' <"$work/err")" ;; esac
    if [ "$ok" = yes ]; then good=$((good + 1)); continue; fi
    bad=$((bad + 1))
    echo "WRONG: $name ($kind): $ok"
    diff "want/$target/$name.out" "$work/out" | head -20
    head -c 1500 "$work/err"
done
echo "$good right, $bad wrong"
[ $bad = 0 ]
