#!/bin/bash
# Runs all programs for this Mac's processor and compares what they print and how they
# end with what is expected. Written for the old bash that comes with macOS.
cd "$(dirname "$0")" || exit 1
here=$PWD
# Another processor's programs may work too: `./run.sh x86_64` with Rosetta.
arch=${1:-$(uname -m)}
[ "$arch" = arm64 ] && brew=/opt/homebrew || brew=/usr/local
good=0; bad=0; other=0
work=$(mktemp -d)
echo "$(sw_vers -productName) $(sw_vers -productVersion), $arch, $(sysctl -n machdep.cpu.brand_string)"
for exe in "bin/$arch"/*/*; do
    case $exe in *.dylib) continue ;; esac
    name=$(basename "$exe"); kind=$(basename "$(dirname "$exe")")
    if [ "$name" = encryption ] && [ ! -e "$brew/opt/openssl@3/lib/libssl.3.dylib" ]; then
        echo "not run: $name ($kind), there is no OpenSSL for this processor from Homebrew"
        continue
    fi
    set -- one "two words"
    unset CLAUDIUM_CPU_SCORE
    [ "$name" = crew_forced ] && export CLAUDIUM_CPU_SCORE=1000
    [ "$name" = pipes_c ] && set -- "$here/$exe"
    mkdir -p "$work/$name-$kind"
    # There is no `timeout`; an alarm outlives the change to another program.
    (cd "$work/$name-$kind" && perl -e 'alarm 60; exec @ARGV or die' "$here/$exe" "$@" >"$work/out" 2>"$work/err" </dev/null) 2>/dev/null
    code=$?
    want=$(cat "want/$name.exit")
    ok=yes
    cmp -s "$work/out" "want/$name.out" || ok="printed something else"
    while IFS= read -r line; do
        grep -qF -- "$line" "$work/err" || ok="its errors lack: $line"
    done <"want/$name.err"
    if [ "$code" != "$want" ]; then
        # Running out of stack: a bus error here, a segmentation fault on Linux.
        if [ "$want" = 139 ] && [ "$code" = 138 ]; then other=$((other + 1)); else ok="ended with $code, not $want"; fi
    fi
    case $name in crew*) echo "$name ($kind): $(tr '\n' ';' <"$work/err")" ;; esac
    if [ "$ok" = yes ]; then good=$((good + 1)); continue; fi
    bad=$((bad + 1))
    echo "WRONG: $name ($kind): $ok"
    diff "want/$name.out" "$work/out" | head -20
    head -c 1500 "$work/err"
done
rm -rf "$work"
echo "$good right, $bad wrong, $other of the right ones ended with a bus error"
[ $bad = 0 ]
