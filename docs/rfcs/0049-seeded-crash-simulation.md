# RFC-0049: Quedas Simuladas com Semente para o Op-Log (pt-BR)

- **Status:** Accepted (2026-12-30; proposed 2026-12-24)
- **Owner:** `uo-db` (as falhas de escrita, só em testes), `uo-world` (o simulador, ao lado de `equivalence.rs`)
- **Depends on:** [RFC-0008](0008-op-log-ledger.md) (recuperação, checkpoints, ramos, retenção; invariantes 1 e 2), [RFC-0003](0003-agent-governance-and-land.md) (o portão local e o CI são o mesmo)
- **Origin:** canal Labs, cards [`zhou2021foundationdb`](../research/02-ecsr-and-deep-time/zhou2021foundationdb.md) e [`sharma2026verifying`](../research/02-ecsr-and-deep-time/sharma2026verifying.md)

## Context

O RFC-0008 promete que uma queda perde no máximo o tick em andamento. Tudo o que um jogador guarda depende disso: a troca que ele fechou, a essência que absorveu, a morte que é para sempre.

O FoundationDB testa promessas assim rodando o sistema inteiro num simulador que injeta falhas a partir de uma semente. Quando algo quebra, a mesma semente quebra de novo. Aqui, metade disso já existe: o tick é determinístico, o `HeadlessShard` roda sem rede, e `equivalence.rs` joga partidas aleatórias e compara o mundo vivo com o recuperado, o repetido e o reconstruído.

O que ainda falta é a falha. Em `equivalence.rs`, a queda acontece sempre **entre** dois ticks, sobre um banco em memória cujo handle continua aberto. Nada é interrompido no meio de uma escrita. Os outros testes de queda são casos escritos à mão, e o único de escrita que falha (`a_failed_write_stops_the_log_until_a_checkpoint`) usa um número de tick que o SQLite não guarda.

| Momento da falha | Coberto hoje |
| :--- | :--- |
| Entre dois ticks | sim, 6 sementes de 200 ticks |
| No meio da gravação de um tick | não |
| No meio de um checkpoint do mundo | não |
| Quando o SQLite passa o WAL para o arquivo principal | não |
| No boot: migração, checkpoint inicial, retenção | não |
| No meio de um rewind | não |
| Disco cheio por alguns ticks, e queda antes de voltar | não: o teste à mão falha por outro motivo, e não cai |

### Uma medição antes de propor

Em 2026-12-24, no commit `ce2e5c7`, um protótipo descartável jogou 40 partidas de 40 ticks com o banco em arquivo (bichos que nascem e andam, checkpoint a cada 11 ticks). Em cada tick cortou três vezes a parte do WAL que aquele tick escreveu, num byte sorteado, e numa delas ainda trocou um bit. Depois abriu a cópia como o shard abre.

| Quedas | Voltou o mundo do tick anterior | Voltou o mundo do tick gravado | Outro mundo | Não abriu |
| ---: | ---: | ---: | ---: | ---: |
| 4.800 | 4.529 | 271 | 0 | 0 |

Duas conclusões. **O caso mais comum já está certo**: esta RFC não conserta um defeito conhecido. E **é barato**: 53 s no total, jogo incluído, em release, cerca de 90 quedas por segundo. O protótipo não chegou às outras linhas da tabela, e é nelas que um erro teria onde se esconder.

## Decision

### 1. Uma semente decide a partida e a falha

O simulador estende o jogo aleatório de `equivalence.rs`, com o banco em arquivo. A mesma semente sorteia os comandos, o momento da falha e o ponto exato dela. Uma falha imprime a semente e o comando que a repete:

```
UO_CRASH_SEED=8841 cargo test -p uo-world crash_simulation -- --nocapture
```

### 2. As falhas usam só o que o SQLite oferece, sem `unsafe`

O workspace proíbe `unsafe`, o que descarta trocar a camada de disco do SQLite. Três técnicas bastam:

- **Queda.** O simulador copia os arquivos do banco antes e depois de uma operação e monta a cópia que uma queda deixaria: o WAL cortado num byte qualquer do trecho novo, com ou sem lixo no fim. Para a passagem do WAL, monta o arquivo principal com parte das páginas novas e o WAL inteiro, que é o que o SQLite deixa no disco se parar ali. Um `wal_autocheckpoint` pequeno faz essa passagem acontecer muitas vezes por partida.
  São imagens montadas depois, e não uma escrita interrompida de verdade. Bastam porque o WAL só cresce no fim e cada trecho dele confere os anteriores: o que uma queda deixa é um começo válido e um resto que não confere. O alvo não é o SQLite, que já é testado assim, e sim **o que o nosso código põe em cada transação** e como o boot lê o que sobrou.
- **Banco sem espaço para crescer.** `PRAGMA max_page_count` no tamanho atual faz a próxima escrita que precisar de uma página nova falhar com `SQLITE_FULL`, e levantar o limite "libera espaço". O `uo-db` ganha uma função para isso, atrás de uma feature `fault-injection` que só os testes do `uo-world` ligam (`dev-dependencies`), porque um `#[cfg(test)]` do `uo-db` não existe para quem depende dele. Ela cobre a reação do shard ao erro, com semente e em qualquer máquina. Não cobre o disco que enche no meio de uma escrita no WAL.
- **Disco cheio de verdade.** Para esse caso, a rodada noturna põe o banco num `tmpfs` de poucos MiB e joga até ele encher. O ponto exato da falha não vem da semente, e por isso não entra no portão.

### 3. O que toda queda tem de respeitar

Depois de cada falha, o simulador abre o banco pelo caminho do boot e confere:

1. **O banco abre.** Uma queda nunca deixa o shard sem subir.
2. **O mundo é um dos que existiram:** o do último tick confirmado ou, se a gravação terminou, o do tick em andamento. Nunca uma mistura.
3. **Nada se duplica nem some:** cada item está num lugar só, e cada personagem de conta existe uma vez.
4. **A vida continua:** a partida segue por mais alguns ticks, e o replay (invariante 2 do RFC-0008) não diverge. Se o log parou e perdeu ticks (`lost_since`), o replay parte do checkpoint que o retomou, e um que tente atravessar a lacuna tem de ser recusado como fora do histórico.
5. **O passado é honesto:** todo tick anterior é reconstruído igual ao que foi, ou o banco responde que ele está fora do histórico. Nunca devolve outro mundo.
6. **Um rewind interrompido** deixa o ramo antigo ativo e intacto, ou o novo completo.

### 4. Poucas sementes no portão, muitas à noite

- `cargo xtask check` roda um conjunto fixo de sementes, com teto de 5 s.
- A rodada noturna (`nightly.yml`, testes `#[ignore]`) faz **10.000 quedas** com sementes novas a cada dia, derivadas da data. No ritmo medido são cerca de dois minutos.
- Uma semente que falhou entra no conjunto fixo, no mesmo PR que a conserta.

## Invariants

1. **A mesma semente no mesmo build falha do mesmo jeito**, no mesmo ponto. A única exceção é o disco cheio de verdade da rodada noturna.
2. **Nada do simulador entra no binário de produção**, e um guard confere que o `uo-server` não liga `fault-injection`.
3. **O simulador acha um defeito plantado.** Um teste grava um tick em duas transações, de propósito, e o simulador tem de acusar.

## Rollout

1. **Fase 1:** queda no meio de um tick e de um checkpoint, com as verificações 1 a 5, o defeito plantado e a rodada noturna. É o protótipo, feito direito.
2. **Fase 2:** banco sem espaço, disco cheio na rodada noturna, e queda enquanto o log está parado (`lost_since`).
3. **Fase 3:** passagem do WAL, boot, migração, retenção e rewind (verificação 6).
4. **Quando for útil:** as partidas passam a incluir trocas, essências e mortes definitivas, os comandos que mais doeriam perder.

Cada fase é um PR, e a 1 já vale sozinha.

## Alternatives rejected

- **Uma camada de disco própria no SQLite (VFS).** Daria controle de cada escrita, mas exige `unsafe`, que o workspace proíbe.
- **Matar o processo de verdade (`kill -9`).** Não se repete por semente e testa menos do que parece: o que o processo já entregou ao sistema operacional sobrevive à morte dele.
- **Simular também a rede.** O shard já grava os comandos na ordem em que chegam, e qualquer ordem é legítima. O que uma rede ruim causa é um problema de sessão, não de persistência.
- **Provar em vez de testar** (`sharma2026verifying`). As provas do artigo são para programas em Go. O que aproveitamos é escrever o invariante como um teste que se confere sozinho (§3).
- **Não fazer nada, já que a medição deu zero.** Ela cobriu o caminho mais simples. O op-log ganha comandos novos quase todo dia, e o preço de descobrir um erro com um jogador é um personagem perdido.

## Not covered

Um disco que mente sobre ter gravado, ou que se corrompe com o tempo, não se resolve aqui: isso pede cópias de segurança fora da máquina, que são outra decisão.

## Open questions

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

Para Clara:

1. **Com o disco cheio, o shard deve continuar aberto?** Hoje continua: ele avisa no log e tenta de novo a cada tick, enquanto os jogadores seguem jogando. Se cair nesse intervalo, tudo desde o começo da falha se perde, e não um tick. *Sugestão:* avisar os jogadores no primeiro minuto e desligar aos cinco, que é o intervalo entre dois autosaves.
2. **Uma falha na rodada noturna deve abrir uma issue sozinha**, ou basta o aviso do CI?
