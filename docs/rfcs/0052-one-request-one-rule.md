# RFC-0052: Um Pedido, Uma Regra: Fala, Menu e Janela (pt-BR)

- **Status:** Proposed (2026-12-25)
- **Owner:** `uo-world` (`requests.rs`)
- **Depends on:** [RFC-0010](0010-server-driven-ui-and-client-fork.md) §2 (janelas e botões), [RFC-0026](0026-people-and-vendors.md) (gente que o shard joga), [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3 (o desmaiado fala e ninguém o atende)
- **Origin:** auditoria operacional do MVP, 2026-12-25, recomendação R21

## Context

O jogador pedia tudo pela fala. Cada serviço tinha uma função que recebia a frase, procurava a palavra, media a distância, via se o jogador estava morto e só então atendia. Eram 17, e já não concordavam: a loja e o ferreiro recusavam um fantasma, o Templo, a estalagem, o coletor e o monumento não olhavam. O desmaio ficava fora de todas, na entrada da fala.

Um menu de contexto que chamasse os serviços por conta própria teria de copiar essas checagens, e um que esquecesse o desmaio atenderia quem está no chão. O botão de uma janela resolvia isso fingindo que o jogador tinha digitado `[progresso`: o texto virava a interface entre duas partes do servidor, e traduzir uma palavra podia quebrar um botão.

## Decision

1. **Quem pede faz um `Request`.** A frase dita e o botão da janela só dizem qual. `Request::said` é o único lugar que lê uma frase como pedido; ela pode ter mais de um ("bank balance").
2. **`ShardState::ask` é o único que decide se alguém atende:** quem faz aquilo, a que distância, e se quem pede pode pedir (fantasma, desmaiado, só explorador). Depois chama o serviço, que cuida do preço e do que acontece e não repete nenhuma dessas checagens.
3. **Um pedido pode apontar para alguém** (`of`). A fala não aponta, e atende o mais próximo que faz aquilo. Um menu aponta para quem foi clicado, e vale a mesma distância. Quem é apontado e não faz aquilo não responde.
4. **Perguntar o preço é parte do pedido** (`Want::Price`), não um texto que cada serviço relê.
5. **Um pedido que abre um cursor confere de novo na escolha**, com a mesma regra (`still_does`). O estábulo guarda a quem se pediu, porque é ele quem fica com o animal.
6. **Dizer o que alguém fez não é pedido.** O testemunho (RFC-0038) segue só na fala, e o grito pelos guardas também, porque ele vale até para quem ficou sem fôlego.

### O que muda para o jogador

- Ninguém atende um fantasma, a não ser para dizer o que faz ("ajuda"). Antes, ele já não pagava nada, porque o mundo recusa, mas começava a descansar na estalagem e ouvia os preços do Templo, do coletor e do monumento.
- Um desmaiado só ouve que não pode quando quem faria aquilo está perto o bastante para ouvir. Antes, bastava alguém do shard a 12 tiles.
- Quem pede para guardar um animal o entrega a quem respondeu, e não a outro mestre de estábulo de quem se aproximou depois.

## Invariants

- Nenhum serviço mede distância até quem o faz, nem olha se quem pede está morto ou desmaiado. O que ele mede é dele: preço, bolsa, vaga.
- Uma entrada nova chama `ask`. Ela não chama o serviço, não monta uma frase para o shard ouvir e entra na tabela de `tests/requests.rs`, que faz cada serviço da cidade por todas as entradas, com quem tem pedras, quem não tem, quem está longe, desmaiado ou morto, e compara as respostas e o mundo.

## Alternatives rejected

- **O menu dizer a palavra por você.** Não duplica regra, mas prende o menu ao idioma, gasta o fôlego de quem clica, faz o personagem falar em voz alta e não sabe apontar: com dois banqueiros por perto, responde o mais próximo.
- **Um `GameCommand` por pedido.** O op-log guarda o que mudou o mundo. Pedir o preço não muda nada, e o que muda já é um comando (`Sell`, `RecoverKnockoutCharge`, `RepairGear`).
- **Uma função de checagem que cada serviço chama.** Seria menos código a mudar, mas o serviço que esquecer de chamá-la compila igual.

## Follow-ups

- ~~O menu de contexto (`0xBF` `0x13` a `0x15`) entra por `ask` com `of`, e na tabela do teste.~~ Feito (`context_menu.rs`, RFC-0010 §3).
- A ordem de compra e a de venda (`0x3B`, `0x9F`) são a segunda metade de um pedido já aceito e seguem com a distância delas (10 tiles, como no ModernUO).
