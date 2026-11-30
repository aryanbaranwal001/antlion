#!/usr/bin/env bash
# Snapshot antlion's output for every pair in out/, and compare a later run with it.
set -euo pipefail
cd "$(dirname "$0")/.."

BIN=target/release/antlion
GOLD=target/golden
NOW=target/current

pairs() { ls out; }

# Fill directory $1 with the output of every mode, per pair and for all pairs at once.
snapshot() {
    rm -rf "$1"
    mkdir -p "$1"
    for p in $(pairs); do
        $BIN --compare "$p" --report all > "$1/$p.txt"
        $BIN --compare "$p" --report all --json > "$1/$p.json"
        $BIN --compare "$p" --report opcodes --detail > "$1/$p.detail.txt"
        $BIN --compare "$p" --report opcodes --dump > "$1/$p.dump.txt"
    done
    $BIN --compare $(pairs) --report all > "$1/all.txt"
    $BIN --compare $(pairs) --report all --json > "$1/all.json"
    $BIN --compare $(pairs) --report all --release > "$1/all.release.txt"
    $BIN --compare $(pairs) --report all --release --json > "$1/all.release.json"
}

case "${1:-}" in
build)
    cargo build --release
    for d in contracts/*/; do $BIN --build "$d"; done
    ;;
save)
    cargo build --release
    snapshot "$GOLD"
    (cd out && sha256sum */*.wasm) > "$GOLD/wasm.sha256"
    echo "OK: saved to $GOLD"
    ;;
diff)
    cargo build --release
    snapshot "$NOW"
    diff -r -x wasm.sha256 "$GOLD" "$NOW"
    echo "OK: output identical"
    ;;
wasm)
    (cd out && sha256sum --quiet -c "../$GOLD/wasm.sha256")
    echo "OK: wasm identical"
    ;;
null)
    cargo build --release
    dir=$(mktemp -d)
    for p in $(pairs); do
        for side in sdk solang; do
            mkdir -p "$dir/out/$p.$side"
            cp "out/$p/$side.wasm" "$dir/out/$p.$side/sdk.wasm"
            cp "out/$p/$side.wasm" "$dir/out/$p.$side/solang.wasm"
        done
    done
    bin=$(realpath "$BIN")
    (cd "$dir" && "$bin" --compare $(ls out) --report all --json) > "$dir/null.json"
    # A build compared with itself: every sdk value equals its solang value, and every diff is 0.
    jq -r '
        (paths(objects and has("sdk") and has("solang") and .sdk != .solang) | "sides differ: \(map(tostring) | join("/"))"),
        (paths(numbers) as $p | select(($p[-1] | tostring | test("diff")) and getpath($p) != 0) | "diff not 0: \($p | map(tostring) | join("/"))"),
        (.failed[] | "failed: \(.name): \(.error)")
    ' "$dir/null.json" > "$dir/problems.txt"
    if [ -s "$dir/problems.txt" ]; then
        head -50 "$dir/problems.txt"
        echo "FAIL: $(wc -l < "$dir/problems.txt") problems, output in $dir"
        exit 1
    fi
    rm -rf "$dir"
    echo "OK: every build matches itself"
    ;;
time)
    cargo build --release
    /usr/bin/time -f "%e s, %M KB" $BIN --compare $(pairs) --report all > /dev/null
    ;;
*)
    echo "usage: scripts/check.sh build|save|diff|wasm|null|time"
    exit 2
    ;;
esac
