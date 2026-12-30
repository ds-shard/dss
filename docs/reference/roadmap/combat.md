# Corpo, Combate & Sobrevivência

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="combat-tactile"></a>

## Combate Tátil & Verbos Físicos

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Swings, armas, armaduras, escala corporal, agarrar, verbos físicos e ameaça | [0023](../../rfcs/0023-combat-and-death.md) (Accepted), [0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) (Accepted), [0051](../../rfcs/0051-threat-and-how-creatures-fight.md) (Proposed) | [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)<br>[`crates/uo-world/src/weapons.rs`](../../../crates/uo-world/src/weapons.rs)<br>[`crates/uo-world/src/armor.rs`](../../../crates/uo-world/src/armor.rs)<br>[`crates/uo-world/src/grapple.rs`](../../../crates/uo-world/src/grapple.rs)<br>[`crates/uo-world/src/physical_verbs.rs`](../../../crates/uo-world/src/physical_verbs.rs)<br>[`crates/uo-world/src/threat.rs`](../../../crates/uo-world/src/threat.rs) |
| **PT2** | ○ Spec | Refinamento de postura, footwork, empurrões e feedback tátil completo | [0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) (Accepted), [0051](../../rfcs/0051-threat-and-how-creatures-fight.md) (Proposed) | [#241](https://github.com/ds-shard/dss/issues/241) |

<a id="death-falls"></a>

## Morte, Quedas, Resgate & Templo

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | 3 cargas de desmaio (Downed), resgate, Templo, corpos e morte permanente | [0023](../../rfcs/0023-combat-and-death.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted), [0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) (Accepted) | [`crates/uo-world/src/knockout.rs`](../../../crates/uo-world/src/knockout.rs)<br>[`crates/uo-world/src/death.rs`](../../../crates/uo-world/src/death.rs)<br>[`crates/uo-world/src/inn_temple.rs`](../../../crates/uo-world/src/inn_temple.rs) |
| **PT2** | ◐ Em voo | Corrigir bloqueio de portal desmaiado, crime em corpo e reparo sem confirmar | [0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) (Accepted) | [#452](https://github.com/ds-shard/dss/issues/452) |
| **A1** | ◌ Papel | Contagem regressiva (Countdown) e Lucidez Terminal na 4ª queda | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0058](../../rfcs/0058-three-pillar-stats-substats-and-countdown.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#599](https://github.com/ds-shard/dss/issues/599) |

<a id="status-effects"></a>

## Veneno, Condições, Cura & Sobrevivência

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Veneno, cura, regeneração, comida e descanso na estalagem | [0029](../../rfcs/0029-poison-and-paralysis.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [`crates/uo-world/src/poison.rs`](../../../crates/uo-world/src/poison.rs)<br>[`crates/uo-world/src/healing.rs`](../../../crates/uo-world/src/healing.rs)<br>[`crates/uo-world/src/regen.rs`](../../../crates/uo-world/src/regen.rs)<br>[`crates/uo-world/src/food.rs`](../../../crates/uo-world/src/food.rs) |
| **PT2** | ○ Spec | Acampamento seguro para logout em andares 4+ | [0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) (Accepted) | [#335](https://github.com/ds-shard/dss/issues/335) |
| **A2** | ○ Spec | Paralisia e condições mágicas (aguardando sistema de magia) | [0029](../../rfcs/0029-poison-and-paralysis.md) (Accepted), [0061](../../rfcs/0061-magic-traditions-professions-and-ability-layer.md) (Suggested) | [#616](https://github.com/ds-shard/dss/issues/616)<br>[#602](https://github.com/ds-shard/dss/issues/602) |

