# RustyDroid Documentation

**RustyDroid** is a Rust-native Android runtime ("Wine for Android") that inspects
and executes APKs on Linux without a virtual machine, KVM, or guest kernel. It is
built for deterministic headless verification and AI-agent automation over MCP.

> 🇧🇷 **O RustyDroid** é um runtime Android nativo em Rust que inspeciona e
> executa APKs no Linux sem VM, sem KVM e sem kernel convidado, projetado para
> automação determinística por agentes de IA via MCP.

## Where to start

| I want to… | Read |
|---|---|
| See what works today and what is next | [Roadmap (M0 → M12)](ROADMAP.md) |
| Check compatibility with a specific app | [Target apps](target-apps.md) · [Compatibility matrix](compat-matrix.md) · [Live nightly run](compat-live.md) |
| Drive the runtime from an AI agent | [MCP tools (52)](mcp-tools.md) · [Screen observation](mcp-observe.md) · [Automation & diagnostics](mcp-automation.md) |
| Write scenario tests | [Suite format & JUnit XML](suite-format.md) |
| Understand a subsystem | [GC](gc.md) · [M9 components & NDK](m9.md) · [Native languages](native-languages.md) · [M10 virtual devices](m10.md) · [M11 WASM](m11-wasm.md) |
| Look up Android API, Jetpack or Play Services support | [API coverage (App. C)](api-coverage.md) · [Jetpack (App. D)](jetpack.md) · [GMS (App. E)](gms.md) |
| Look up language/engine support | [Engine registry (App. G)](engine-registry.md) |
| Understand a design decision | [ADR index](adr/README.md) |
| Find older reports | [Archive](archive/README.md) |

Generated pages (compatibility matrix, API coverage, Jetpack, GMS, engine
registry, MCP tools) are produced from versioned data in `data/` or from the
code, and checked for drift in CI. Edit the source or the generator, never the output.

## Project files

Root documents are linked on GitHub, because mdBook only renders what is under `docs/`:

- [`README.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/README.md) · [`README.en.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/README.en.md) — overview and quickstart
- [`RustyDroid.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/RustyDroid.md) — master specification (v2.1)
- [`CONTRIBUTING.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/CONTRIBUTING.md) · [`GOVERNANCE.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/GOVERNANCE.md) · [`CODE_OF_CONDUCT.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/CODE_OF_CONDUCT.md)
- [`SUPPORT.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/SUPPORT.md) · [`SECURITY.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/SECURITY.md) · [`CHANGELOG.md`](https://github.com/nadabgfccvd/RustyDroid/blob/main/CHANGELOG.md)

## Building this book locally

```console
mdbook build docs
```

The site is written to `target/mdbook/` (see [`book.toml`](book.toml)). CI also
checks internal links with `python3 scripts/check_md_links.py`.
