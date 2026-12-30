# RFC-0054: O Controle da Auditoria: Prazos, PAINT Mensal e Quem Começa (pt-BR)

- **Status:** Accepted (2026-12-30; proposed 2026-12-26)
- **Owner:** `scripts/agent/audit`, `docs/audit/`
- **Depends on:** [RFC-0003](0003-agent-governance-and-land.md) (guards e `land`), [RFC-0007](0007-autonomous-agent-swarm.md) (worktrees e os dois harnesses), [RFC-0039](0039-github-projects-issue-workflow.md) (issues e quadro)

## Context

A auditoria operacional do MVP (2026-12-25) deixou recomendações numeradas, e o único rastro delas no repositório é uma linha da RFC-0052 (R21). Nenhuma tinha data para começar. Uma recomendação só andava quando um ciclo de trabalho a escolhia por conta própria em `board ready`, e nada avisava quando ninguém escolhia. Também não havia plano do que auditar depois.

O dono pediu quatro coisas: prazo de início esperado e limite em cada recomendação, monitoramento contínuo, outra equipe de agentes (em qualquer harness) que de fato comece as recomendações no prazo, e um PAINT mensal feito pela auditoria.

## Decision

1. **Cada recomendação é um arquivo em `docs/audit/recommendations/`**, com `expected_start` (quando deveria começar) e `latest_start` (quando esperar vira falha). Sem as duas datas o arquivo não passa nos guards. Se ela começou ou terminou, quem diz é a issue, não o registro.
2. **As datas originais nunca mudam.** A execução pode propor um novo par de datas uma vez por recomendação, antes do limite. A proposta é uma tabela só no arquivo, então uma segunda não tem onde caber. Vale quando a auditoria aprova. Enquanto espera, o início esperado fica suspenso e o limite não. Sem decisão até o limite, a proposta caduca.
3. **Duas equipes separadas.** `auditor` planeja, recomenda, monitora e decide propostas. `audit-dispatcher` começa e distribui. Cada parte do registro diz quem a assinou (`<harness>/<papel>`), e a assinatura da equipe errada não passa.
4. **Começar é um ato, não uma escolha.** `scripts/agent/audit dispatch` pega o que chegou à data, primeiro o atrasado, abre a issue, assume, cria o worktree e inicia um executor em `claude`, `agy` ou `opencode`. Uma issue sem ninguém não conta como iniciada. Um ciclo não escolhe issues com o label `audit`.
5. **PAINT mensal** em `docs/audit/paint/AAAA-MM.toml`: as recomendações que começam no mês e as auditorias que a equipe fará. O monitoramento cobra o plano 5 dias antes do mês e aponta o que começa no mês e ficou fora dele. O primeiro é o de janeiro de 2027.
6. **O monitoramento roda sempre.** `audit.yml` compara o registro com as issues de hora em hora e mantém uma issue com o que está atrasado, parado, a iniciar ou esperando a auditoria; só comenta quando surge algo novo. `scripts/agent/audit tick` faz uma rodada na máquina do dono e chama uma equipe só quando há trabalho para ela, em harnesses diferentes se houver dois.

## Invariants

- `cargo xtask guards` recusa recomendação sem as duas datas, data original alterada, recomendação apagada, segunda proposta, decisão trocada e assinatura do papel errado. O histórico é comparado com o ponto em que o branch saiu de `main`.
- Quando não dá para ler as issues, a recomendação aparece como "sem leitura". Ela nunca é tida como não iniciada, para não ser iniciada duas vezes.
- `dispatch` lê o registro de `main`, não o do checkout.

## Limits

- A assinatura é declarada, não provada: os agentes usam a mesma conta do GitHub. O guard pega o engano, não a má-fé.
- O GitHub monitora sozinho, mas não inicia agentes. Para começar no prazo, `tick` precisa rodar numa máquina com os harnesses instalados e autenticados.
- Um executor sem ninguém olhando só faz o que as permissões do harness dele já liberam. `agy` nega o que precisaria perguntar, e as regras dele ficam na máquina, não aqui.
- As recomendações de 2026-12-25 não foram importadas: o relatório não está no repositório, e datas inventadas não seriam prazos. O monitoramento lembra disso até a importação.

## Alternatives rejected

- **Só campos de data no quadro.** Qualquer agente os muda sem deixar rastro, e a regra de uma mudança só não teria quem a cobrasse.
- **Suspender o limite enquanto a proposta espera.** Propor viraria um jeito de adiar.
- **A própria auditoria começar o trabalho.** Ela passaria a avaliar o que fez.
- **Iniciar agentes no GitHub Actions.** Exigiria guardar lá as credenciais dos harnesses, e a execução deixaria de servir a `agy` e `opencode` do mesmo jeito.
- **PAINT anual.** O repositório muda demais em um mês para um plano de um ano valer.

## Follow-ups

- Importar as recomendações de 2026-12-25 com `scripts/agent/audit new` e marcar `imported = true` em `docs/audit/audit.toml`.
- Deixar `scripts/agent/audit tick` agendado na máquina do dono.
