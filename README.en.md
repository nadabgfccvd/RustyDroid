<p align="center">
  <img src="logo.png" alt="RustyDroid" width="180" />
</p>

<h1 align="center">🦀 RustyDroid (English)</h1>

<p align="center">
  <strong>Rust-native Android runtime: run and inspect real APKs on Linux.<br/>No VM. No KVM. No guest kernel.</strong><br/><br/>
  <em>🇧🇷 Main bilingual README: <a href="./README.md">README.md</a> · Master specification: <a href="./RustyDroid.md">RustyDroid.md</a></em>
</p>

<p align="center">
  <a href="https://github.com/nadabgfccvd/RustyDroid/actions/workflows/ci.yml"><img src="https://github.com/nadabgfccvd/RustyDroid/actions/workflows/ci.yml/badge.svg" alt="CI"/></a>
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0"/>
  <img src="https://img.shields.io/badge/MSRV-1.97.0-orange" alt="MSRV 1.97.0"/>
  <img src="https://img.shields.io/badge/API-9%20%E2%86%92%2036-brightgreen" alt="Android API 9→36"/>
  <img src="https://img.shields.io/badge/floor-Motorola%20Moto%20E5-informational" alt="Floor: Motorola Moto E5"/>
</p>

> ⚠️ **Under development, mostly incomplete.** The [compatibility matrix](docs/compat-matrix.md)
> is the honest measure of what runs.

## 1. Overview

RustyDroid is a clean-room Rust Android runtime ("Wine for Android") built for
headless automation and AI agents:

- **APK and DEX parsing** (`rd-apk`, `rd-dex`): bounds-checked parsers for ZIP/ZIP64,
  binary `AndroidManifest.xml`, `resources.arsc`, v1/v2/v3 signatures, and
  `classes*.dex` (validated against baksmali 2.5.2).
- **Deterministic Dalvik VM and framework** (`rd-vm`, `rd-framework`): generational
  mark/sweep GC ([gc.md](docs/gc.md)), an opt-in Cranelift integer JIT
  ([ADR 007](docs/adr/007-cranelift-leaf-jit.md)), Activity/Fragment lifecycles,
  RecyclerView, SharedPreferences, offline OkHttp, SQLite/Room, notifications, IME,
  widgets, accessibility, and programmable virtual devices ([m10.md](docs/m10.md)).
- **Isolated native code** (`rd-ndk`, opt-in `native` feature): x86_64, arm64-v8a and
  armeabi-v7a ELF libraries run in an isolated Unicorn worker, never directly on the host CPU
  ([m9.md](docs/m9.md), [native-languages.md](docs/native-languages.md)).
- **Software rendering** (`rd-render`): headless rasterizer with `tiny-skia` and
  `rustybuzz` text shaping over the bundled DejaVu Sans, deterministic PNG output, and
  uiautomator-compatible UI trees. Not Android-fidelity; see [ADR 019](docs/adr/019-renderer-tiny-skia-pendente.md).
- **AI-agent control plane** (`rd-agent`): a JSON-RPC 2.0 MCP server (`rd mcp`) with
  **52 structured tools**, subscribable `rustydroid://screen` resources, screen
  observation without screenshots ([mcp-observe.md](docs/mcp-observe.md)), and a `--live` browser viewer.

## 2. Core contracts

| Contract | Value / rule |
|---|---|
| Android API range | `minSdkVersion 9` for execution ([ADR 016](docs/adr/016-api-floor-9.md); API 9–25 best-effort T0, 26–36 full tiers) → `targetSdk 36` |
| Hardware floor | Motorola Moto E5 (`data/devices.toml`): 1024 MB RSS cap ([ADR 015](docs/adr/015-moto-e5-process-rss-1gb.md)), 256 MB app heap, 0.25× CPU factor |
| Errors | Structured `{code, cause, suggestion, module_id}`; unmodeled surfaces return `NOT_IMPLEMENTED` |
| Determinism | Fuel budgets, virtual clock, deterministic GC, reproducible PNG frames |
| Memory safety | `unsafe` is forbidden in the workspace except the audited `rd-ndk` and `rd-jni` crates |
| Rust MSRV | 1.97.0 |
| License | [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE) |

## 3. Quickstart

```sh
# Build the CLI
cargo build --release -p rd-cli

# Inspect an APK's manifest, permissions, signing and engine signatures
./target/release/rd inspect path/to/app.apk

# Run an APK headlessly and dump UI state
./target/release/rd app run path/to/app.apk

# Run a JSON scenario suite and write JUnit XML
./target/release/rd test tests/suites/contract-no-app.json --junit report.xml

# Measure startup and memory against the Moto E5 floor
./target/release/rd perf path/to/app.apk --json

# Start the MCP server (optional live browser viewer)
./target/release/rd mcp --live 127.0.0.1:7878
```

Optional `rd-cli` features: `jit` (Cranelift JIT, enabled at runtime with `RD_JIT=on`),
`native` (isolated `.so` execution), `native-engines` (bounded C/C++/Rust adapters),
`wasm-engine` (WebAssembly MVP bridge, [m11-wasm.md](docs/m11-wasm.md)).

## 4. Status

The authoritative status and definitions of done are in [docs/ROADMAP.md](docs/ROADMAP.md).
Summary: M0, M2, M3, M5, M6, M8, M9 and M10 are implemented; M1, M4 and M7 are partial or
in progress; M11 (engines) has the WASM slice S1 landed, with React Native, Mono and Flutter
pending; M12 (GitHub ecosystem, v1.0) is partial.

APKs below the API floor are inspected normally, and every execution surface
(`rd app run` and MCP) answers with a structured `BELOW_FLOOR`, never a crash.

## 5. Architecture

| Crate | Responsibility |
|---|---|
| `rd-apk` | ZIP, AXML, ARSC, signatures, manifest model |
| `rd-dex` | DEX parser and smali disassembler (fuzzed) |
| `rd-vm` | Dalvik VM, GC, Android host surfaces |
| `rd-framework` | Versioned tables: permissions, devices, behavior switches, API/Jetpack/GMS catalogs |
| `rd-stub-tables` | Relocation-free static stub descriptor tables |
| `rd-jni`, `rd-ndk` | JNI descriptors and ELF loader with isolated worker (the only crates allowed `unsafe`) |
| `rd-render` | Headless software renderer and PNG encoder |
| `rd-engine-registry` | 28-engine catalog, detection, feature-gated adapters |
| `rd-engine-wasm` | Pure-Rust WebAssembly MVP decoder and executor |
| `rd-agent` | MCP server (52 tools), observation, `rd test` runner |
| `rd-cli` | The `rd` binary |
| `rd-testsupport` | Deterministic test fixtures (APK, DEX, AXML, ARSC, ELF) |
| `xtask` | Generated scoreboards and docs drift checks |

## 6. Documentation

- **Start here:** [docs/index.md](docs/index.md) · [docs/ROADMAP.md](docs/ROADMAP.md) · [RustyDroid.md](RustyDroid.md) (specification v2.1)
- **Compatibility (generated):** [matrix](docs/compat-matrix.md) · [API coverage (App. C)](docs/api-coverage.md) · [Jetpack (App. D)](docs/jetpack.md) · [Play Services (App. E)](docs/gms.md) · [engine registry (App. G)](docs/engine-registry.md)
- **Agents:** [MCP tools](docs/mcp-tools.md) · [observation](docs/mcp-observe.md) · [automation](docs/mcp-automation.md) · [test suites](docs/suite-format.md)
- **Decisions:** [ADR index](docs/adr/README.md) · **History:** [archive](docs/archive/README.md)

## 7. Contributing, security and license

- [CONTRIBUTING.md](CONTRIBUTING.md): start here for PRs. Found an API that doesn't work? Open a `compat-gap` issue.
- [SUPPORT.md](SUPPORT.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · [GOVERNANCE.md](GOVERNANCE.md)
- [SECURITY.md](SECURITY.md): private vulnerability reporting.
- [CHANGELOG.md](CHANGELOG.md)

Dual-licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE), at your option.
