#!/usr/bin/env bash
# Measure the standalone kodecs-aec WASM probe. Run from the workspace bench shell:
#   nix develop .#bench --command ./kodecs-aec-harness/wasm-bench.sh
set -euo pipefail

command -v wasm-opt >/dev/null || { echo 'wasm-opt is required from the bench shell' >&2; exit 1; }
command -v brotli >/dev/null || { echo 'brotli is required from the bench shell' >&2; exit 1; }
command -v node >/dev/null || { echo 'node is required' >&2; exit 1; }

target_dir=${CARGO_TARGET_DIR:-target}
probe="$target_dir/wasm32-unknown-unknown/release/examples/wasm_bench.wasm"
optimized=$(mktemp)
compressed=$(mktemp)
trap 'rm -f "$optimized" "$compressed"' EXIT

for flags in '' '-C target-feature=+simd128'; do
	if [[ -n $flags ]]; then name=simd128; else name=scalar; fi
	RUSTFLAGS="$flags" cargo build --release -p kodecs-aec-harness --example wasm_bench --target wasm32-unknown-unknown
	wasm-opt -Oz -o "$optimized" "$probe"
	brotli -f -q 11 -o "$compressed" "$optimized"
	size=$(wc -c < "$compressed")
	ms=$(node - "$optimized" <<'NODE'
const fs = require('node:fs');
const wasm = fs.readFileSync(process.argv[2]);
const instance = new WebAssembly.Instance(new WebAssembly.Module(wasm));
const start = performance.now();
instance.exports.main();
process.stdout.write(((performance.now() - start) / 2000).toFixed(3));
NODE
)
	echo "$name: $size bytes Brotli, $ms ms per 10 ms quantum"
done
