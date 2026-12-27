<p align="center">
  <img src="logo.png" alt="RustyDroid" width="180" />
</p>

<h1 align="center">🦀 RustyDroid</h1>

<p align="center">
  <strong>Rust-native Android runtime — run real APKs on Linux.<br/>No VM. No KVM. No guest kernel.</strong><br/><br/>
  <em>Runtime Android em Rust — executa APKs reais no Linux.<br/>Sem VM. Sem KVM. Sem kernel convidado.</em>
</p>

<p align="center">
  <a href="https://github.com/nadabgfccvd/RustyDroid/actions/workflows/ci.yml"><img src="https://github.com/nadabgfccvd/RustyDroid/actions/workflows/ci.yml/badge.svg" alt="CI"/></a>
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0"/>
  <img src="https://img.shields.io/badge/spec-v2.1-8A2BE2" alt="Spec v2.1"/>
  <img src="https://img.shields.io/badge/platform-Linux%20x86__64-lightgrey" alt="Platform: Linux x86_64"/>
  <img src="https://img.shields.io/badge/API-9%20%E2%86%92%2036-brightgreen" alt="Android API 9→36"/>
  <img src="https://img.shields.io/badge/built%20with-AI%20assistance-FF6F00" alt="Built with AI assistance"/>
</p>

> ⚠️ **Under development, mostly incomplete.** Use it to explore and to build
> agent workflows, not as a drop-in Android replacement. The
> [compatibility matrix](docs/compat-matrix.md) is the honest measure of what runs.

## What it is

RustyDroid is a "Wine for Android". Instead of emulating a whole Android OS,
it parses APKs and executes them natively:

- 📦 **Parses** APKs: ZIP, binary `AndroidManifest.xml`, `resources.arsc`, `classes.dex`, v1/v2/v3 signatures.
- ⚙️ **Executes** Dalvik bytecode in a **Rust VM** (interpreter, with an opt-in Cranelift JIT).
- 🧩 **Implements** `android.*` framework APIs natively, and reports unmodeled ones as typed `NOT_IMPLEMENTED` errors.
- 🎨 **Renders** the UI in software: headless PNG with text shaping over the bundled DejaVu Sans.
- 🤖 **Is driven through MCP**: 52 structured tools for AI agents, with screen observation that needs no screenshots.

Você também pode ler a versão em português: [seção PT-BR](#-sobre-pt-br).

| | Traditional emulator | **RustyDroid** |
|---|---|---|
| Needs KVM/VMX | ✅ for speed | ❌ never |
| Guest OS in RAM | 2–4 GB | **0** |
| Boot time | minutes | **no boot** |
| Agent control | adb, screen scraping | **MCP: 52 structured tools** |
| Performance floor | modern desktop | **Motorola Moto E5 (2 GB RAM)** |

## Example: inspect an APK

```console
$ rd inspect golden-apks/org.fdroid.fdroid.apk
package            org.fdroid.fdroid  v2.0.2 (2000052)
label              F-Droid (resolved @0x7f110045)
SDK                min 24 · target 37 · compile 37
api floor          OK (≥ 9)
signing            v1, v2, v3
permissions (31 declaradas; tabela: 175 permissões)
  auto-granted: 14 · runtime-pending: 7 · special: 5 · denied-system: 0 · unknown: 0 · not requested: 3 · app-defined: 2
    (not requested = fora da janela do targetSdk: maxSdkVersion vencido ou since_api acima do alvo)
components (36: activity×10 · activity-alias×3 · provider×4 · receiver×9 · service×10)
```

The example is the real output of `rd inspect` on the F-Droid 2.0.2 reference
APK (`sha256 19d51fad482239f6df6a99120e34513667e9a86d136dafdc4a211a68c3327b52`).
The APK is not versioned; run `./golden-apks/fetch.sh` to download it.
`cargo test -p rd-cli --test readme_inspect` fails if this block drifts from the binary.

## Quickstart

```sh
# Build the CLI
cargo build --release -p rd-cli

# Inspect an APK: manifest, permissions, signing, engine signatures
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

A quick MCP check: `rd mcp --describe-tools` prints the live tool catalog.

## Status

Authoritative status and definitions of done live in [docs/ROADMAP.md](docs/ROADMAP.md).

| Milestone | Scope | Status |
|---|---|---|
| M0 | Workspace, CI, APK inspector, permission engine | ✅ |
| M1 | DEX parser and disassembler | ⚠️ partial |
| M2 | Dalvik interpreter | ✅ |
| M3 | Essential framework (Activity, Handler/Looper, Resources) | ✅ |
| M4 | Rendering and UI dump | ⚠️ partial |
| M5 | MCP agent | ✅ |
| M6 | Test executor (`rd test`, JUnit XML) | ✅ |
| M7 | Performance gate on the Moto E5 profile | 🟡 in progress |
| M8 | Real-world compatibility (RecyclerView, Room, WorkManager…) | ✅ |
| M9 | Advanced components and isolated NDK | ✅ (review done) |
| M10 | Programmable virtual devices | ✅ |
| M11 | Engines: WASM S1 landed; React Native, Mono, Flutter pending | 🟡 in progress |
| M12 | GitHub ecosystem: docs site, live matrix, releases → v1.0 | 🟡 partial |

**Floors.** `minSdkVersion 9` for execution ([ADR 016](docs/adr/016-api-floor-9.md)):
API 9–25 is best-effort tier T0, 26–36 are the full tiers. The ceiling is
`targetSdk 36`. The hardware floor is the Moto E5. APKs below the API floor are
inspected normally, and execution answers with a structured `BELOW_FLOOR`.

**Exit codes** (public contract for agents): `0` ok · `1` error · `2` `NOT_IMPLEMENTED` · `4` VM error (`rd vm exec`) · `64` usage.

## Features

- **Agents see the screen as data.** `observe` returns visible text, tap targets and icons. Subscribable `rustydroid://screen` resources, `tap_text "Continuar"`, and a live browser viewer (`rd mcp --live`). → [mcp-observe.md](docs/mcp-observe.md)
- **Garbage-collected app heap.** Generational mark/sweep, default 256 MB budget, collects between tool calls and inside long Java calls. → [gc.md](docs/gc.md)
- **Experimental Cranelift JIT.** Off by default: build with `--features jit` and set `RD_JIT=on`. Tested on x86_64 only. → [ADR 007](docs/adr/007-cranelift-leaf-jit.md)
- **C/C++/Rust APKs (opt-in).** `--features native-engines` enables bounded adapters for project-owned demonstration APKs. These are not claims of universal NDK support. → [native-languages.md](docs/native-languages.md)
- **Reliable automation.** Structured selectors, guarded taps, presence/absence waits, byte-exact incremental logs, typed error snapshots. → [mcp-automation.md](docs/mcp-automation.md)
- **Virtual devices.** Camera, GPS, sensors, biometrics, programmable by the agent. → [m10.md](docs/m10.md)
- **Registries as data.** Permissions (175), devices, behavior switches, API coverage, Jetpack (46 libraries), Play Services (21 services, "no GMS" mode), and 28 engines are versioned TOML in `data/`.

Optional `rd-cli` features: `jit` (Cranelift JIT), `native` (isolated Unicorn
execution of guest `.so` files, [m9.md](docs/m9.md)), `native-engines`
(bounded C/C++/Rust adapters), `wasm-engine` ([m11-wasm.md](docs/m11-wasm.md)).

## Architecture

| Crate | Responsibility |
|---|---|
| `rd-apk` | ZIP/ZIP64, binary AXML, ARSC, v1/v2/v3 signatures, manifest and permissions |
| `rd-dex` | DEX parser and baksmali-compatible disassembler (fuzzed) |
| `rd-vm` | Dalvik VM, generational GC, Android host surfaces (`androidx`, M8–M10) |
| `rd-framework` | Versioned tables: permissions, devices, behavior switches, API/Jetpack/GMS catalogs |
| `rd-stub-tables` | Relocation-free static stub tables, extracted from `rd-vm` for faster builds |
| `rd-jni` / `rd-ndk` | JNI descriptors and ref frames / ELF loader and isolated Unicorn worker (the only crates allowed `unsafe`) |
| `rd-render` | Headless software renderer (`tiny-skia`, `rustybuzz`), deterministic PNG, UI dump |
| `rd-engine-registry` | 28-engine catalog, signature detection, feature-gated adapters |
| `rd-engine-wasm` | Pure-Rust WebAssembly MVP decoder and sandboxed executor |
| `rd-agent` | MCP server (`rd mcp`, JSON-RPC 2.0, 52 tools), observation, `rd test` runner |
| `rd-cli` | The `rd` binary |
| `rd-testsupport` | Deterministic APK, DEX, AXML, ARSC and ELF builders for tests |
| `xtask` | Generates the scoreboards and checks docs drift (`cargo xtask verify-docs`) |

Dependencies point downward only (`rd-apk` → `rd-dex` → `rd-vm` → …).

## Documentation

- **Start here:** [docs/index.md](docs/index.md) · [docs/ROADMAP.md](docs/ROADMAP.md) · [RustyDroid.md](RustyDroid.md) (master specification v2.1)
- **Compatibility (generated):** [matrix](docs/compat-matrix.md) · [API coverage (App. C)](docs/api-coverage.md) · [Jetpack (App. D)](docs/jetpack.md) · [Play Services (App. E)](docs/gms.md) · [engine registry (App. G)](docs/engine-registry.md)
- **Agents:** [MCP tools](docs/mcp-tools.md) · [observation](docs/mcp-observe.md) · [automation](docs/mcp-automation.md) · [test suites](docs/suite-format.md)
- **Decisions:** [ADR index](docs/adr/README.md) · **History:** [archive](docs/archive/README.md)

## Contributing, security, license

- [CONTRIBUTING.md](CONTRIBUTING.md) — start here for PRs. Found an API that doesn't work? Open a `compat-gap` issue.
- [SUPPORT.md](SUPPORT.md) · [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) · [GOVERNANCE.md](GOVERNANCE.md)
- [SECURITY.md](SECURITY.md) — private vulnerability reporting.
- [CHANGELOG.md](CHANGELOG.md)

Dual-licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE), at your option.

> 🤖 **Built with AI, heavily.** Specification, architecture, code and CI are
> developed with heavy AI assistance. Every change passes review gates (tests,
> fuzzing, benchmarks). **AI-assisted, human-directed.**

---

<details id="-sobre-pt-br">
<summary>🇧🇷 Sobre (PT-BR)</summary>

**RustyDroid** é uma "Wine para Android": em vez de emular um sistema Android
inteiro (lento sem KVM), ele parseia APKs diretamente e executa o bytecode Dalvik
numa **VM escrita em Rust**, com as APIs `android.*` implementadas nativamente,
renderização por software e um **modo para agentes de IA (MCP)** com 52
ferramentas estruturadas.

- **Piso de hardware:** Motorola Moto E5 (Snapdragon 425, 2 GB RAM). Os budgets de performance são calibrados nele.
- **Piso de API:** `minSdkVersion 9` para execução ([ADR 016](docs/adr/016-api-floor-9.md)); teto `targetSdk 36`.
- **Status e roadmap:** [docs/ROADMAP.md](docs/ROADMAP.md). Especificação completa: [RustyDroid.md](RustyDroid.md).
- **Desenvolvido com auxílio pesado de IA**, com revisão humana e gates de teste.

</details>

---

<p align="center">
  <sub>🦀 RustyDroid — Android without Android. Made with 🤖 AI assistance + ☕ human review.</sub>
</p>
