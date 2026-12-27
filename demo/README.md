# kodecs browser lab

This directory contains a static, zero-backend browser lab. `just demo-build` emits the complete site to `demo/dist/`, including the isolated Rust/WASM wrapper, its size manifest, MP4Box.js for local demuxing, license notices, and short permissively licensed fixtures. The browser performs decoding and encoding locally. No API, relay, upload endpoint, or runtime server is required.

## Build and test

Use the dedicated shell so wasm-bindgen, Binaryen, snek tools, Bun, and Chromium are available.

```sh
nix develop .#demo --command just demo-build
nix develop .#demo --command just demo-test
```

The wrapper has its own Cargo workspace at `demo/wasm/Cargo.toml`. wasm-bindgen and its lockfile stay isolated from the root workspace. If a codec graduates to native Rattle, `demo-build` runs the normal `just/rattle.py check` path before compiling.

## Cloudflare Pages

Cloudflare Pages build workers do not provide this repository's Nix shell. Build the static artifact in CI or locally with `nix develop .#demo --command just demo-build`, then publish the resulting `demo/dist` directory with Wrangler.

```sh
nix develop .#demo --command just demo-build
nix shell nixpkgs#wrangler --command wrangler pages deploy demo/dist --project-name kodecs-browser-lab
```

[`web/_headers`](web/_headers) sets the Content Security Policy on Pages, and the smoke test serves the same headers. A Pages project can also deploy an uploaded `demo/dist` artifact from CI. The output is static and needs no backend. A local preview needs only a static file server, such as `python3 -m http.server --directory demo/dist`.
