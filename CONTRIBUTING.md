# Contributing to RustyDroid

> 🇧🇷 [Versão em português abaixo](#contribuindo-com-o-rustydroid-pt-br)

First off, thank you! RustyDroid is an ambitious project and every contribution counts.

## 🤖 Our AI-assisted development policy

This project is **developed with heavy AI assistance** (specification → architecture →
code → CI). That's a feature, not a bug — and it applies to contributions too:

- ✅ AI-generated contributions are **allowed and expected**
- ✅ Every contribution (AI or human) passes the same review gates: CI, tests, lint
- ✅ Be transparent: note in the PR description whether/how AI was used
- ❌ **Human review is mandatory** — AI output is never merged blindly

## 🧭 The golden rules (from the spec — see [RustyDroid.md](./RustyDroid.md))

1. **No silent failures** — a missing API must return a structured
   `NOT_IMPLEMENTED(module_id)` error and be registered in `docs/compat-matrix.md`
2. **Compatibility beats elegance** — when in doubt, choose what keeps a real APK running
3. **Zero copied code** from ATL/Robolectric (conceptual inspiration only)
4. **Moto E5 floor is a contract** — any feature must fit the `moto-e5` performance
   budgets; blowing a budget is a release-blocking bug *(note: the CI/release
   `golden-perf` job currently runs with a temporary `continue-on-error: true`
   waiver while cold-start latency is brought back under the 1500 ms floor; see
   `.github/workflows/ci.yml`)*
5. **Feature-gated everything** — each checklist module is a Cargo feature; the minimal
   build must compile without any optional module

## 📋 How to contribute

### Report bugs / request features
- Found something an APK needs that we don't implement? Open a **`compat-gap` issue**
  (template provided) — it feeds the compatibility scoreboard
  (`docs/compat-matrix.md`, regenerated and verified in CI by `cargo xtask compat-report`)
- UI bugs: include the `get_ui_tree` JSON and a screenshot if possible

### Submit code
1. Fork + branch (`feat/my-feature`, `fix/my-fix`, `docs/my-docs`)
2. Follow **Conventional Commits** (`feat:`, `fix:`, `docs:`, `ci:`, `chore:`…)
3. Run the local checks enforced in `.github/workflows/ci.yml`:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
   - `cargo test --workspace` (and feature gates such as `--no-default-features` / `--all-features` on `rd-engine-registry`, `--features native`, `--features jit`, `--features wasm-engine` when touching those subsystems)
   - `cargo deny --locked check advisories bans licenses sources`
   - Regenerate/verify generated docs when changing compatibility or engine registry data:
     `cargo xtask compat-report`, `cargo xtask engine-report`, `cargo xtask engine-spec`
   - For parser/VM boundary changes, see [`docs/FUZZING.md`](./docs/FUZZING.md)
4. Every new module: unit tests + integration tests with real fixtures
5. No `unsafe` outside `rd-ndk`/`rd-jni` (`unsafe_code = "forbid"` is enforced at workspace level; any `unsafe` in `rd-jni`/`rd-ndk` requires an ADR note)
6. PR template filled — done!

### Architecture decisions
Big changes (new engine, IPC model, GC strategy…) require an **ADR**
(Architecture Decision Record) at `docs/adr/NNN-title.md` *before* the code PR.

## 📮 Review process

- Maintainers aim to review PRs within **48–72h**
- CI must be green (docs integrity, lint, tests, feature/native/golden gates)
- **RD Sentinel retired** (ADR 010, amendment 2026-11-11). There is no
  separate anti-regression sentinel gate in CI; the historical guide lives at
  [`docs/archive/rd-sentinel.md`](./docs/archive/rd-sentinel.md).
- Do not weaken a performance or test baseline in the same PR that introduces a
  regression. Baseline changes require before/after artifacts and maintainer
  approval.
- `compat-gap`-fixing PRs get priority — they grow the compatibility scoreboard
  (`docs/compat-matrix.md`, regenerated and verified in CI by `cargo xtask compat-report`)

---

# Contribuindo com o RustyDroid (PT-BR)

Obrigado por querer contribuir! 🦀

## 🤖 Política de desenvolvimento assistido por IA

Este projeto é **desenvolvido pesadamente com auxílio de IA** (especificação →
arquitetura → código → CI). Contribuições geradas por IA são **permitidas e
esperadas** — mas toda contribuição passa pelos mesmos gates (CI, testes, lint),
e **revisão humana é obrigatória** antes do merge.

## 🧭 Regras de ouro

1. **Nenhuma falha silenciosa** — API ausente responde `NOT_IMPLEMENTED(module_id)`
   estruturado e entra na `compat-matrix.md`
2. **Compatibilidade > elegância**
3. **Zero código copiado** de ATL/Robolectric
4. **Piso Moto E5 é contrato** — estourou budget = bug bloqueante *(nota: o job
   `golden-perf` no CI/release roda temporariamente com `continue-on-error: true`
   enquanto a latência de cold-start volta ao piso de 1500 ms; ver
   `.github/workflows/ci.yml`)*
5. **Tudo com feature-gates** — build mínimo compila sem nenhum módulo opcional

## 📋 Como contribuir

- **API faltando?** Abra uma issue **`compat-gap`** (template pronto) — ela
  alimenta a matriz de compatibilidade (`docs/compat-matrix.md`,
  regenerada e verificada no CI por `cargo xtask compat-report`)
- **Código:** Conventional Commits + checagens do CI (`cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`,
  `cargo test --workspace`, `cargo deny --locked check advisories bans licenses sources`,
  `cargo xtask compat-report` / `engine-report` / `engine-spec` quando aplicável,
  e [`docs/FUZZING.md`](./docs/FUZZING.md) para parsers/limites da VM)
- **Anti-regressão:** CI verde e baselines de performance e de teste
  preservadas (o RD Sentinel foi retirado; ver ADR 010)
- **Decisões de arquitetura:** ADR antes do PR de código

Obrigado por fazer o Android rodar sem Android! 🦀
