> **ARQUIVADO em 2026-12-27: Medição de base de latência MCP de 2026-11-05 em uma máquina específica.** Vigente: [`mcp-tools.md`](../mcp-tools.md) e [`gc.md`](../gc.md) para o comportamento atual.

# Latência MCP do Comprix v1.6.0: medição de base (2026-11-05)

Medição reproduzível com `scripts/comprix_latency.py` (um processo `rd mcp` por
sessão, cronometro do write da requisição até a resposta parseada).

**Metas do projeto:** lançamento 450 ms com observe desligado; cada ferramenta
MCP 345 ms com observe ligado.

## Condições da medição (desvios explícitos)

- Binário: `rd` com o perfil **`profiling`** (`CARGO_BUILD_JOBS=1`,
  `CARGO_PROFILE_PROFILING_LTO=off`, `CARGO_PROFILE_PROFILING_CODEGEN_UNITS=32`,
  `CARGO_PROFILE_PROFILING_DEBUG=0`). O perfil `release` (LTO thin, codegen-units=1)
  foi morto pelo kernel por falta de memória na sandbox de 2 GB (SIGKILL no
  `rd_vm`). Os números de release podem diferir; o perfil de release precisa ser
  medido em máquina com mais memória.
- Máquina: sandbox Linux, 2 vCPU, ~2 GB RAM. **Não é Moto E5.**
- APK: `comprix-v1.6.0-x86_64-release.apk` (x86_64, 23 MB).
- Fluxo: install → launch → observe → tap "Pular" → wait 1000 → tap "Nova lista" →
  swipe 800 ms → key BACK → screenshot → ui_tree. Launch com observe desligado em
  sessão própria.
- Três execuções; a tabela mostra a mediana e as amostras.

## Resultado (mediana de 3 execuções)

| chamada | mediana ms | amostras ms | meta ms | atinge |
|---|---:|---|---:|---|
| launch (observe desligado) | 642.4 | 736.9, 642.4, 621.0 | 450 | não |
| launch (observe ligado) | 1002.4 | 1002.4, 1113.2, 996.1 | 345 | não |
| install | 15.9 | 15.9, 17.4, 15.4 | 345 | sim |
| observe | 0.3 | 0.3, 0.2, 1.5 | 345 | sim |
| tap_text "Pular" | 1267.9 | 1237.6, 1267.9, 1350.0 | 345 | não |
| wait 1000 | 79.0 | 79.1, 79.0, 78.0 | 345 | sim |
| tap_text "Nova lista" | 557.6 | 557.6, 544.6, 607.9 | 345 | não |
| swipe 800 ms | 1513.9 | 1625.1, 1470.5, 1513.9 | 345 | não |
| key BACK | 338.9 | 405.0, 337.2, 338.9 | 345 | sim (no limite) |
| screenshot | 104.8 | 106.0, 103.4, 104.8 | 345 | sim |
| ui_tree | 0.5 | 0.5, 0.6, 0.4 | 345 | sim |

## Leitura

- **Não atingido:** lançamento (642 ms sem observe; 1002 ms com observe, 2,2× a
  meta de 450 ms), o primeiro toque de navegação (1,2–1,35 s), o toque em
  "Nova lista" (~560 ms), o swipe sobre a lista (~1,5 s).
- Fora da meta por pouco ou dentro: `wait`, `screenshot`, `observe`, `ui_tree`,
  `install`.
- A latência do swipe sobe de ~90 ms (tela de onboarding) para ~1,5 s depois da
  navegação para a tela de listas. O custo está no frame da lista (composição e
  registro de display list), não no gesto.
- Estes números são base, não aprovação. Nenhuma meta foi relaxada.

## Golden ponta a ponta (2026-11-05)

`scripts/comprix_golden.py` roda o fluxo real do Comprix v1.6.0 (mesmo caminho de
`scripts/comprix-regression.py`): onboarding "Pular" → "Nova lista" → chip "Compra do Mês"
→ "Criar e adicionar itens" → campo de item → `type_text` "2 kg de arroz" (`replace`) →
ENTER. Asserções no texto visível do app: "Adição rápida", "Arroz", "2 x kg", "1 item".
Nada é simulado: passa pelo parser do app, Compose e Room.

**Resultado: GOLDEN PASSOU em 3 de 3 execuções** (`rd` perfil `profiling`, 2 vCPU/2 GB).

| passo | ms (exec. 1 / 2 / 3) | meta 345 ms |
|---|---|---|
| tap "Pular" | 1178,8 / 1250,6 / 1308,4 | não |
| tap "Nova lista" | 472,3 / 466,8 / 473,5 | não |
| wait 1500 (sheet) | 1287,9 / 1270,7 / 1394,8 | não |
| tap chip "Compra do Mês" | 253,8 / 258,9 / 261,2 | sim |
| tap "Criar e adicionar itens" | 2556,1 / 2659,8 / 2677,9 | não |
| tap campo de item | 61,4 / 63,8 / 58,8 | sim |
| type_text "2 kg de arroz" | 355,8 / 366,3 / 349,2 | não (no limite) |
| key ENTER | 1297,2 / 1289,2 / 1328,6 | não |
| wait 500 + observe | 156,5 / 197,5 / 155,8 | sim |

Ou seja: o caminho funcional está verde, mas a latência por ferramenta **não** atinge a meta
em 6 dos 9 passos. A maior parte é a criação da lista e o ENTER do item (~2,6 s e ~1,3 s).

**Desvio no roteiro corrigido durante a validação.** A primeira versão pulava o chip de
sugestão e falhava: o campo vem com "Compras de janeiro" preenchido e o botão não navega.
Não é regressão do app: o caminho do regressão real usa o chip. Registrado para não
repetir o erro.
