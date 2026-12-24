# RFC-0047: Core Headless em Rust (`anima-client`) e Integração de `UODynamapper` sem Descarte do `dss-client`

- **Status:** Proposed (2026-12-24)
- **Amends:** [RFC-0017](0017-shard-client.md) §1 e §7 (trilha B em Rust volta a ser direção ativa como core headless compartilhado e base de avaliação de renderer Bevy/UODynamapper), [RFC-0042](0042-the-only-client-is-dss-client.md) §1 e §4 (caminho incremental de evolução do `dss-client` sem descartar o que já existe)
- **Owner:** `dss-client`, `uo-protocol`, `uo-data`, `uo-smoke`
- **Depends on:** [RFC-0002](0002-uo-network-protocol-quirks.md), [RFC-0006](0006-design-pillars.md) (Pilar B6), [RFC-0010](0010-server-driven-ui-and-client-fork.md), [RFC-0017](0017-shard-client.md), [RFC-0042](0042-the-only-client-is-dss-client.md)

## Contexto

O `ds-shard/dss-client` atual é um fork disciplinado do **Godot Ultima Online (GUO)** (Godot 4.7 .NET / C#), com quase todo o código próprio isolado em `godot/GUO/src/Notatree/` (~20 hooks rastreados em `docs/UPSTREAM_TOUCHES.md`), além de `cli/`, `testers/` (Python) e `tools/notatree_tests/`. Ele já entrega cliente jogável, shaders (`body_scale`, `miasma_grey`), ferramentas de mapa/authoring (`--map-edits`) e testes ponta a ponta.

Ao mesmo tempo, dois projetos open-source em **Rust** cobrem exatamente as próximas lacunas arquiteturais e visuais do projeto:

| Projeto | Licença | Arquitetura & Diferenciais | O que resolve para nós |
| :--- | :--- | :--- | :--- |
| **`uotavern/anima-client`** | MIT / Apache-2.0 | Core **sans-IO** (`anima-core`: protocolo, `World`, A\*, parser tipado de gumps) + `anima-assets` (`.mul`/`.uop`) + `anima-session` (TCP/NDJSON) + `anima-contract-json` (`Observation`/`Action`). Casca leve (Tauri + PixiJS) consumindo o mesmo core que agentes de IA. | Torna o cliente **core-first**: agentes, `testers/` e UI humana compartilham um único core headless em Rust, sem precisar subir Godot/GPU para testar ou operar IA. |
| **`cbnolok/UODynamapper`** | Apache-2.0 | Renderer **Rust + Bevy + wgpu** com pacotes `.uddp` (`lib/udd-container`, `lib/udd-assets`, `lib/udd-conv`), parser **`lib/uocf`** (Classic, Enhanced e Kingdom Reborn), 4 estilos visuais (**Classic**, **Enhanced**, **KR-like**, **UOD-Painterly**), **RIFE ×2/×4** (interpolação neural de sprites via wgpu compute), ***measured strides*** (reduz *foot sliding*), iluminação/sombras por andar, **`lib/ec-effects/effect-gltf`** (`.glb` de efeitos Enhanced Client) e **`tools/webmap-export-cli`** (pirâmide WebP + Leaflet). | Entrega pipeline moderna de assets/mapas, renderização em Rust/wgpu de alta qualidade e exportação web de mapas — tudo em licença Apache-2.0, compatível com o ecossistema do shard. |

Precisamos aproximar o `dss-client` dessas duas referências **sem jogar fora** o que já construímos no `ds-shard/dss` e no `dss-client`.

## Decisão

Adotamos uma evolução **em 3 fases, sem reescrita *big-bang***. O `dss-client` (Godot/GUO) continua sendo o cliente oficial jogável durante toda a transição ([RFC-0042](0042-the-only-client-is-dss-client.md)).

### Fase 1 — Contrato `Observation`/`Action` versionado + `UODynamapper` como toolchain offline

1. **Contrato JSON versionado (`Observation` / `Action`, inspirado em `anima-contract-json`):**
   - Formalizar uma fronteira única e versionada entre o cliente e seus consumidores (`cli/notatree`, MCP, `testers/`, agentes externos).
   - O `Notatree/Agent` atual no Godot passa a falar esse contrato primeiro — desacoplando `cli/`, skills e `testers/` dos objetos internos do GUO.
2. **Uso imediato do `UODynamapper` fora do caminho crítico de jogo:**
   - **`tools/webmap-export-cli`** sobre os mapas exportados por `uo-server --export-maps` (Rafdonia e 1º andar) para gerar mapas web navegáveis (Leaflet/WebP) úteis para design, depuração e crônicas do shard.
   - **`lib/uocf` e `lib/ec-effects/effect-gltf`** como toolchain de inspeção/conversão de assets (incluindo efeitos Enhanced Client para `.glb`) e prototipagem do pipeline `.uddp` para nossos mapas procedurais (`RafdoniaTerrain` e `DungeonFacet`).

### Fase 2 — `dss-client-core` (sans-IO) e `dss-client-session` em Rust (padrão `anima-core` + `anima-session`)

Separamos o núcleo puro da camada de rede, **reaproveitando o que já existe no `ds-shard/dss`**:

- **`dss-client-core` (sans-IO / headless):** reaproveita `uo-types` (tabela única de pacotes, seriais, coordenadas), `uo-crypto` (Huffman, XOR/Twofish), `uo-protocol` (encode/decode sem `unsafe`) e `uo-data` (`.mul`/`.uop`, `RafdoniaTerrain`, `DungeonFacet`, `FractalTerrain`, walk Z, LOS). Acrescenta `ClientWorld` (estado projetado do jogador), pathfinding A\* sobre `uo-data`, parser tipado de gumps e `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md)) e o protocolo das capabilities já existentes em `0xBF 0x4E54` (`body_scale`, `miasma_grey`, `skills_ext`).
- **`dss-client-session` (camada de I/O, análoga a `anima-session`):** reaproveita os padrões de handshake TCP e loop de pacotes de `uo-smoke::WireClient` (`TcpStream` / `tokio`) e expõe a ponte NDJSON com o **mesmo contrato `Observation`/`Action` da Fase 1**.

**Ganho imediato:** `testers/`, bots de carga e agentes de IA passam a rodar 100% headless em Rust, sem GPU e sem instanciar Godot, enquanto o `dss-client` (Godot) segue intacto para jogadores humanos.

### Fase 3 — Frontend Humano sobre `dss-client-core` (opções avaliadas)

Com o `dss-client-core` maduro e falando o contrato versionado, avaliamos três caminhos para o frontend humano:

| Opção | Arquitetura | Vantagens | Riscos / Custos |
| :--- | :--- | :--- | :--- |
| **3A — Recomendada: Bevy/wgpu (`UODynamapper`) + `ui_tree`** | `dss-client-core` (rede/estado/agentes) acoplado a um renderer Bevy/wgpu apoiado em `UODynamapper` (`lib/uocf`, `lib/udd-assets`, `.uddp`, KR-like, RIFE ×2/×4, *measured strides*), mantendo o Godot/GUO exclusivamente como **editor de mundo/authoring** (`--map-edits`). | Stack 100% Rust nativa em Linux/macOS/Windows; melhor qualidade visual (iluminação/sombras por andar, KR-like, RIFE); pipeline `.uddp` pronta para streaming de Rafdonia e Labirinto; UI dirigida pelo servidor para o catálogo de skills em 2 camadas ([RFC-0046](0046-original-skills-catalog.md)) e folhas de Essência desacopladas de `skills.mul`. | Exige integrar input/UI de jogo (`ui_tree`, paperdoll, inventário, combate) sobre Bevy/egui ou overlay web, além do esforço inicial de ponte com `.uddp`. |
| **3B — GDExtension no Godot** | Embute `dss-client-core` dentro do `dss-client` (Godot/GUO) via GDExtension. | Um único binário; mantém Depth World, shaders existentes e editor de mapas juntos. | Mantém dependência de Godot 4.7 .NET e C#; não aproveita nativamente Bevy/RIFE/KR-like do `UODynamapper`. |
| **3C — Tauri + PixiJS** (estilo `anima-client`) | Casca web leve sobre `dss-client-core`. | Muito rápido construir UIs ricas (`ui_tree`, catálogo da [RFC-0046](0046-original-skills-catalog.md), crônicas) em HTML/CSS. | Inferior ao `UODynamapper` em iluminação por andar, sombras KR-like e interpolação neural RIFE. |

A decisão final entre **3A**, **3B** e **3C** será tomada após um spike curto de Fase 1+2 (comparando custo real de renderizar a praça de Rafdonia exportada via `uo-server --export-maps` no `UODynamapper` com um cliente `dss-client-core` conectado ao shard).

## Higiene de Licenças e Fronteiras

- **Compatibilidade de licenças:**
  - `uotavern/anima-client`: **MIT / Apache-2.0** (pode inspirar ou ser reutilizado com atribuição).
  - `cbnolok/UODynamapper`: **Apache-2.0** (bibliotecas `uocf`, `udd-container`, `udd-assets`, `udd-conv`, `effect-gltf` podem ser usadas como dependência ou referência, mantendo notices Apache-2.0).
  - GUO (base do `dss-client`): **BSD-2-Clause**.
  - Extensões `Notatree/` do `dss-client`: **AGPL-3.0-or-later** (compatível com Apache-2.0; não copiar código AGPL para crates Apache-2.0/BSD).
- **Zero assets proprietários:** nenhum arquivo `.mul`, `.uop`, `.uddp` gerado de cliente EA ou peso licenciado é commitado no repositório.
- **Zero quebra de `ds-shard/dss`:** os crates de servidor (`uo-ecsr`, `uo-world`, `uo-db`) não ganham nenhuma dependência de Bevy, Tauri, Godot ou `wgpu`.
- **Capabilities preservadas:** todo protocolo específico continua protegido por bits anunciados em `0xBF 0x4E54` ([RFC-0042](0042-the-only-client-is-dss-client.md) §3).

## Invariantes

1. `dss-client-core` permanece **sans-IO / headless**: zero dependência de janela, GPU, áudio, Godot, Bevy ou Tauri.
2. O contrato `Observation` / `Action` é versionado e único entre `Notatree/Agent` (Godot), `dss-client-core` (Rust), `cli/`, MCP e `testers/`.
3. Durante as Fases 1 e 2, toda mudança no `dss-client` continua respeitando `UPSTREAM_TOUCHES.md` e mantendo o jogo funcional.
4. Nenhum arquivo gerado pelo `UODynamapper` contendo arte da EA entra no Git.

## Alternativas Rejeitadas

- **Reescrever o cliente inteiro do zero antes de ter `dss-client-core` e o contrato `Observation`/`Action`:** descartaria o cliente jogável, os `testers/` e o editor de mapas antes de haver substituto testado.
- **Ignorar o `UODynamapper` e reimplementar renderizador/iluminação/RIFE/conversor UOP internamente:** reinventaria ferramentas já maduras, em Rust e sob Apache-2.0.
