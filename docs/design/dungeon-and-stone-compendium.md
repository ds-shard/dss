# Dungeon and Stone: compêndio de mecânicas

*Pesquisa de 18 de dezembro de 2026.*

> **Referência da obra, não decisão de design.** Este compêndio descreve o que o romance e os wikis de fãs dizem. O que vale no shard é o que as [RFCs](../rfcs/README.md) e os outros documentos de [design](README.md) decidem.

## Sobre a obra e as fontes

*Dungeon and Stone* é um RPG indie estrangeiro, single player, em pixel art 2D, com morte permanente e um sistema de crescimento por essências; o protagonista, Bjorn Yandel (Biyorn Yandel), acorda dentro dele no corpo de um bárbaro recém-chegado à cidade de Rafdonia.

- **Obra:** *게임 속 바바리안으로 살아남기* (*Surviving the Game as a Barbarian*). Autor: 정윤강 (Jeong Yoon-kang). Editora: 제이플미디어 (JFL Media). Publicada na Naver Series desde 31/03/2021; tradução em inglês pela Yonder desde 2022. Também há webtoon (manhwa).
- **Situação:** o Namu Wiki registra 944 capítulos coreanos e um hiato por tempo indeterminado desde 10/06/2026; o Novel Updates lista 802 capítulos traduzidos.
- **Aviso do próprio autor (citado no Namu Wiki):** ele perdeu os arquivos de linha do tempo e de cenário durante a publicação, o que explica janelas de status e datas inconsistentes em capítulos posteriores.

**Legenda de confiabilidade usada no compêndio**

- **\[cap. N\]** lido no texto traduzido da novel (capítulo da tradução em inglês). Pode diferir alguns números da numeração coreana.
- **\[Fandom, cap. N\]** tirado do wiki em inglês, que cita o capítulo.
- **\[Namu\]** tirado do Namu Wiki coreano, que é escrito por fãs e quase não cita capítulos. É a fonte mais completa, mas não verificada.
- **(dedução de fã)** ou **(não confirmado)** quando a própria fonte marca assim ou quando há conflito.

Uma pegadinha de tradução atravessa todo o material: a tradução inglesa usa “level” tanto para **nível** do personagem (1, 2, 3...) quanto para **grau** de monstros, essências e exploradores (9 é o mais baixo, 1 o mais alto). Aqui, “grau” é sempre a escala de 9 a 1 e “nível” é a progressão do personagem.

## Estrutura do mundo: Rafdonia e o labirinto

O mundo inteiro se resume a uma cidade murada, Rafdonia, e a um labirinto de 10 andares que abre uma vez por mês; tudo o que a cidade come e gasta vem das pedras mágicas tiradas de lá.

### Origem e cosmologia

- A superfície ficou inabitável há milhares de anos por uma maldição de uma bruxa. Rafdonia foi poupada e abriu uma passagem para outra dimensão, que é o labirinto. \[Namu\]
- O labirinto foi achado pelo “último grande sábio”. O monumento central do 1º andar homenageia “o último dos grandes sábios, Diplan Groundel Gabrilius”. \[cap. 27\] Estudiosos do mundo suspeitam que ele criou a dimensão em vez de descobri-la, pelo monumento e pelo terreno que se restaura sozinho. (teoria dentro da obra) \[Namu\]
- Uma teoria de um estudioso “do fim do mundo” diz que o labirinto funciona com força vital (생명력), não com mana, e que as mortes dos exploradores o alimentam; a família real esconderia isso. (teoria dentro da obra) \[Namu\]
- Outros mundos só alcançam dimensões “feitas” (만들어진 차원); Rafdonia seria uma delas. \[Namu\]
- O mundo do jogo está 150 anos à frente da versão que o protagonista jogou; várias quests e locais mudaram nesse intervalo. \[Namu\]

### Rafdonia

Última cidade-fortaleza, cercada por um muro de 30 m. A terra é cinza, sem lavoura e sem rios, então comida, água e metal saem de pedras mágicas transmutadas por alquimistas. \[Namu\]

| Distrito | Números | Função e regras |
| --- | --- | --- |
| Kardon (황도 카르논), a capital real | 1 | Realeza e nobreza. A entrada exige reputação alta. |
| Komelbi (컴멜비) | 2 a 5 | Comércio e “mercado livre”. |
| Noumtree (노움트리) | 6 | Resort nobre, policiamento rígido; só nobres e certos trabalhadores. Limite de 3 guardas por grupo. Construído sobre a terra santa dos draconianos, onde há pecuária e agricultura com ajuda de homens-fera e elfos. |
| Ravigion (라비기온) | 7 a 13 | Onde mora cerca de 70% da população. Ali ficam as praças dos portais (차원광장). |
| Bipron (비프론) | 14 | Antigo distrito de Ravigion virado zona de exílio. O círculo mágico “Mãe da Proteção” estaria quebrado e um veneno de bruxa se manifesta após os 15 anos; gangues controlam a comida. |

Fonte da tabela: \[Namu\].

Serviços citados: estalagens, carruagens públicas (250 pedras para plebeus, 500 para bárbaros), transporte militar (cerca de 1 milhão de pedras por viagem), Biblioteca Central, casas de câmbio, Leilão do Céu (lances livres), mercado negro acessado por teleporte e templos. \[Namu\]

### O labirinto: ciclo mensal

- Abre uma vez por mês. Quem perde a abertura fica na cidade até a seguinte. \[cap. 3\]
- A entrada é um portal aberto na praça dimensional; o guia anuncia o fechamento a 10, 5 e 1 minuto. \[cap. 3\] O ponto de chegada lá dentro é aleatório. \[Namu\]
- Só se sai quando acaba a janela de tempo do andar; então o labirinto expulsa todos que estão naquele andar. Quem volta sempre reaparece na cidade ao meio-dia do dia seguinte, não importa quanto tempo ficou. \[Namu\]
- Os andares 1 a 5 se reiniciam todo mês. Do 6º em diante o tempo é contínuo e marcas feitas em pedras persistem. \[Namu\]
- Para descer um andar é preciso achar e abrir o portal daquele andar. Ganha-se 2 de experiência ao abrir o primeiro portal, um “feito” que pode se repetir. \[cap. 22\]
- A maior parte dos andares absorve luz; a visão cai para cerca de 10 m. No 1º andar, cristais iluminam e tochas são dispensáveis. \[Namu\]
- Só o que o jogo classifica como “item” sai do labirinto. Outros materiais e cadáveres exigem magia de distorção (왜곡). \[Namu\]
- O tempo do labirinto corre diferente do tempo da cidade, então exploradores envelhecem mais rápido que pessoas comuns. Um mês na Terra equivale a cerca de cinco meses no mundo. \[Namu\]

### Os 10 andares

| Andar | Nome | Fecha após | Características principais |
| --- | --- | --- | --- |
| 1 | Caverna de Cristal (수정동굴) | 168 h (7 dias) | Formato de formigueiro, terreno muda a cada entrada. Quatro portais para o 2º andar, um por direção, cada direção com um tipo de monstro: lobos-lâmina (leste), gnomos (oeste), ghouls (sul), goblins (norte). O centro tem os quatro tipos e o monumento do sábio. Monstros de grau 9. Atravessar do oeste ao centro levou mais de um dia \[cap. 27\]. |
| 2 | Quatro campos | 240 h (10 dias) | Covil das Feras (leste, cânion), Terra dos Mortos (sul, mortos-vivos, sem armadilhas), Deserto de Rocha (oeste, gnomos, kobolds, golens, vermes de areia), Floresta dos Goblins (norte, cheia de armadilhas, oito portais e abrir um petrifica os outros). Graus 9 e 8. |
| 3 | Caminho do Peregrino (순례자의 길) | 15 dias | Mais de dez campos conectados, monstros em escala maior. A Floresta da Bruxa cerca o portal do 4º andar: desorientação, alucinações, bússola não funciona; o “Olho da Bruxa” aparece após 12 h e chega ao estágio 5 em 84 h. A Cabana da Bruxa é zona segura para até 5 pessoas, por 8 h (sacrificar um cadáver na lareira dá mais 8 h). |
| 4 | Torre do Céu (천공의 탑) | 23 dias | Andar em estágios com quatro escadas: Coragem (monstros aleatórios, 4 h entre estágios), Sabedoria (atalho que pula 5 estágios, com armadilhas), Paciência (o mais difícil, baú de recompensa), Destino (menos de 5% das vezes; três seguidas abrem campo oculto). Fecha para novos \~5 min após a primeira entrada. O estágio 100 dá acesso ao 5º andar. |
| 5 | Grande Reino Demônio (대마경) | 30 dias | Mundo aberto para caçadas de clã. Primeira entrada dá +20 de poder da alma. Acampamento inicial seguro. Cânions de fogo (custos de recurso ×1,5), gelo e espectros. Monstros renascem de espelhos. |
| 6 | Grande Mar (대해) | 60 dias | Viagem marítima: navegador obrigatório, navio construído com materiais da ilha inicial Raimia. Ilhas com eventos, como a Ilha do Tesouro (só Mimics que podem dar itens numerados) e a Ilha da Caveira. |
| 7 | Continente Sombrio (암흑대륙) ou Rocha de Gelo (아이스록) | 75 dias | Duas rotas. No Continente Sombrio não há cura e o poder sagrado é bloqueado. Na Rocha de Gelo, frio, fome e itens espaciais desativados; no fundo do Olho da Geleira a cura se inverte. Andar considerado muito difícil. |
| 8 | Terra da Aurora (여명의 땅) | não informado | Menor andar em área. Área segura sem monstros. Sempre há uma fenda aberta; vencê-la abre portais para o 9º e de volta ao 8º. Primeira entrada dá +50 de poder da alma. Começo das “profundezas” (심층). |
| 9 | Túmulo das Estrelas (별무덤) | não informado | Meteoros criam luz vermelha num raio de \~50 m; impacto direto a 5 m mata na hora. Raios depois do impacto geram Gigazerios (grau 2). Porta dos Espíritos leva ao Salão Eterno, com quatro campos elementais. |
| 10 | Abismo (심연) | não informado | Tem o Portão do Abismo, que exige os seis Tesouros da Criação (창세보구). Enigma em ordem; errar pode matar o grupo. Ladrilhos-armadilha perto do portão matam na hora. |

Fonte da tabela: \[Namu\], exceto onde indicado. O Namu avisa que o início da obra trocou oeste e sul no 1º andar.

### Andares subterrâneos e campos ocultos

- **Subsolo 1, Arquivo de Registros (기록 보관소):** entrada por um monumento do 1º andar com escrita antiga; três “fragmentos sem nome” abrem o portal, que fecha com 60 pessoas. Não tem saída própria. Mar prateado onde boiam itens perdidos; ciclo de 50 dias com uma “estação das chuvas” (dias 14 a 21) em que chovem monstros. Ilhas com fábricas e bibliotecas que invocam monstros. \[Namu\]
- **Campos ocultos (히든 필드):** sem guardião e fecham junto com o andar. Exemplos: o Labirinto de Larkaz no 4º andar (redistribui atributos igualmente entre os membros, chefe minotauro), o Espelho de Fogo no 5º, Atlante no 6º (não dá para fugir, custos ×2) e o Inferno, ao qual se chega abrindo errado o “convite de Dedrius”. \[Namu\]
- **Colapso dimensional (차원붕괴):** evento raríssimo, cerca de 1 em 100 partidas no jogo original. Ladrilhos viram portais aleatórios e o grupo pode ser jogado em qualquer andar; ondas separadas por calmarias de pelo menos 8 h. Recorde de sobrevivência: 14 ondas. Um colapso encerrou a “Geração de Ouro” das grandes expedições. \[Namu\]
- **Limite de expedições:** expedições dos andares superiores costumam ter 30 pessoas por causa do limite do portão dimensional, e do 7º andar em diante a versão aprimorada do portão não funciona. \[Namu\] A escola de magia Dertha e Jakad abre portões para até 30 pessoas. \[Namu\]

## Fendas (rifts) e guardiões

Fendas são masmorras instanciadas dentro de cada andar, com um guardião no fim; são a única fonte de essências de guardião e de itens numerados, e contam como um andar acima em dificuldade.

### Regras gerais

- “Um labirinto dentro do labirinto”, instanciado, ao contrário do labirinto compartilhado. \[cap. 27\]
- O labirinto treme sempre que uma fenda abre. \[cap. 28\] Abrem em posição aleatória. \[Namu\]
- **Recarga em ciclos (aberturas mensais):** uma fenda do 1º andar leva no mínimo três ciclos para reabrir, costuma abrir a cada cinco ou seis, e oito seria o máximo; forçar a abertura dentro de três ciclos não tem efeito. É a investigação do próprio protagonista. \[cap. 27\] O Namu diz “a maioria abre em 4 a 5 ciclos, garantida em 8” e que fendas naturais exigem ao menos o 3º dia dentro do andar. \[Namu\]
- Na tentativa do cap. 28, a última fenda do 1º andar tinha aberto oito meses antes, e uma personagem calcula que ela “tinha de abrir” nos três dias seguintes ao 4º dia. \[cap. 28\]
- **Abertura forçada:** no 1º andar, oferecer pedras mágicas específicas ao monumento central abre um portal preto para a fenda ligada à oferenda. \[cap. 27\] Cada uma das quatro fendas do 1º andar tem sua oferenda (pedra de grau 8 de um tipo de monstro). \[Namu\]
- **Entrada:** quem entra primeiro forma o time, como um “pareamento automático” com estranhos. \[cap. 27, cap. 28\] Quando a fenda abre naturalmente, surgem milhares de portais pelo andar e eles podem se fechar quase na hora. \[cap. 28\]
- **Saída:** a fenda é cercada por uma barreira; só se sai derrotando o guardião e usando o portal que aparece. \[cap. 28; Namu\]
- **Saque:** a party divide pelo número de pessoas (no cap. 28, excluindo o carregador). Disputas por saque se resolvem com dados. \[cap. 28; Namu\]
- Há variantes raras com outro guardião ou monstros mais fortes. Os registros falam em mais de 100 fendas. \[Namu\]
- A dificuldade de uma fenda equivale à do andar seguinte: uma fenda do 8º andar tem dificuldade de 9º. \[Namu, página principal\]

### Fendas conhecidas

| Andar | Fenda | Guardião | Notas |
| --- | --- | --- | --- |
| 1 | Cidadela Sangrenta (핏빛성채) | Cavaleiro Amaldiçoado Blater ou Duque Vampiro Cambormir | Oferenda: pedra de Deathfiend. Monstros de grau 7 ou menor \[cap. 28\]. É a fenda do início da obra \[cap. 27 a 44\]. |
| 1 | Caverna Glacial (빙하굴) | Tirano Tarunbas ou Fera Corrompida Kirdui | Oferenda: pedra de fera de grau 8. |
| 1 | Mina Verde (녹색 탄광) | King Slime | Oferenda: pedra de goblin de grau 8. |
| 1 | Tumba de Aço (강철의 묘) | Homem de Ferro Ildium | Oferenda: pedra do deserto de grau 8. |
| 2 | Deserto das Armas (총포 사막) | não informado | Perfuração de armas de fogo muito aumentada; kobolds com armas. |
| 3 | Templo Branco (백색신전) | Cavaleiro do Apocalipse | Única fenda do 3º andar, fecha no dia 13. Cinco portais; parties competem pela sala do chefe. |
| 4 | Ruínas Douradas (황금 유적) | Kalpion Presa Dourada | Recompensas em dinheiro. |
| 4 | Floresta dos Doppelgängers (도플갱어 숲) | Doppelgänger | Exige estágio 25 ou mais. Usa pedras da verdade. |
| 5 | 11 fendas | Pianil Senhor do Fogo, Gigante Infernal Herja, Guardião de Almas Hausiel, Mortis o Sonhador e outros | Dez são só para times; a Ilha do Paraíso é de entrada individual, até 30 pessoas, com três rotas de vitória (sobreviver 10 dias, ser o último vivo ou limpar a caverna). |
| 7 ou 8 | Mausoléu de Valantis (발란티스의 묘궁) | Valantis, a Estrela Caída | — |
| 8 | Covil do Dragão Vermelho (적룡의 심처) | Dragão Vermelho (grau 1) | Exige grupo de nível 9 ou mais. |
| 8 | Palácio do Senhor do Gelo | não informado | “Acessível pela fenda do 8º andar” \[cap. 27\]. |

Fonte da tabela: \[Namu\], exceto onde indicado.

### Senhores de andar (계층군주)

- Chefes que guardam andares. Têm um nome verdadeiro e um apelido; a essência leva o apelido, como “Essência do Caos” (senhor do 3º andar) e “Essência da Escuridão” (senhor do 7º andar, cuja ativa Aniquilação Estelar é tida como o ataque mais forte do jogo). \[Namu\]
- Matar o primeiro senhor de um andar teria liberado a abertura de fendas naquele andar. (não confirmado) \[Namu\]

## Raças

São seis raças, cada uma com uma forma própria de se fortalecer além das essências; os não humanos somam cerca de 1% da população e, exceto os draconianos, pagam várias vezes o imposto dos humanos. \[Namu\]

| Raça | Traço de fortalecimento | Pontos fortes | Restrições |
| --- | --- | --- | --- |
| Humanos | Aura (오러), só humanos | Mais numerosos; podem ser usuários de aura, magos, magos de espírito ou sacerdotes; bom potencial de fim de jogo | — |
| Bárbaros | Marcas espirituais (혼령각인) | Mais vida de todas as raças, muita força, usam armadura de adamantium, mente forte | Sem talento mágico; não nadam; proibidos de trabalho comum na cidade \[cap. 3\] |
| Anões | Bênção dos Equipamentos (무구의 축복) | Itens numerados rendem 1,5×; ferreiros têm desconto de imposto | — |
| Homens-fera (수인) | Contrato com Fera Espiritual (영혼수) | Agilidade base alta, faro forte | Contrato só para os talentosos |
| Elfos (요정, “fadas” na tradução) | Magia de espírito (정령술) | Sentidos excepcionais, detectam armadilhas, andam em silêncio | Rixa com bárbaros desde a Guerra das Relíquias |
| Draconianos (용인족) | Escamas de dragão, Palavra de Dragão (용언) | Atributos base altos; Medo de Dragão passivo | Não jogáveis em Dungeon and Stone; população pequena |

Fonte da tabela: \[Namu\], salvo indicação.

### Humanos

- **Aura:** sempre em forma de lâmina, cor varia por usuário. Ignora 90% da armadura e 90% da resistência mágica. Só cerca de 1 em 100 cavaleiros tem o talento. Por causa dos cavaleiros de aura, a classe dominante nunca deixa de ser humana. \[Namu\]
- Cavaleiros ganham poder com uma combinação de essências própria de cada família. \[Namu\]
- Imposto bem menor; um emprego na cidade sustenta a vida toda. Ter um filho dá 20 anos de redução de imposto. \[Namu\]
- Classe oculta só de humanos: Sacerdote de Karui (카루이의 사제), que exige sacrifícios vivos regulares e libera do 5º andar para cima. \[Namu\]

### Bárbaros

- Cultuam o deus ancestral Behel-laa (베헬라). \[Namu\] O cap. 2 mostra o chefe chamando de “espírito maligno” um jovem que agiu estranho no rito. \[cap. 2\]
- **Rito de maioridade (성인식):** cada candidato escolhe uma arma; quem fala bobagens ou não avança quando chamado é tachado de espírito maligno e executado ali. Depois o grupo vai direto ao labirinto. \[Namu; cap. 2 e 3\]
- Mortalidade: metade morre na primeira entrada, metade dos sobreviventes na seguinte, cerca de 90% em meio ano. \[Namu\]
- O coração de bárbaro foi declarado material mágico valioso pela Torre dos Magos, o que levou à caça de bárbaros (depois proibida quando Bjorn vira chefe). \[Namu\]
- Falam informalmente com todos menos o rei; quebrar promessa feita com honra de guerreiro é vergonha. \[Namu\]
- **Terra Santa (성지):** floresta que funciona como creche coletiva; bárbaros da cidade mandam os filhos para lá. A raça do filho segue a mãe; gravidez dura cerca de 4 meses. \[Namu\]
- **Marcas espirituais (혼령각인):** tatuadas por xamãs desde a infância, canalizam energia de materiais mágicos. Cada estágio custa: 1º 550 mil pedras, 2º 1 milhão, 3º 2 milhões, 4º 4 milhões, 5º 8 milhões; do 6º em diante exigem subprodutos de monstros de grau 5 e 4. No 3º e no 6º estágios escolhe-se um caminho (Alma de Chama, Alma de Aço, Alma Selvagem e outros), e escolher fecha os outros. Bjorn segue a Alma das Armas; o equipamento cresce junto quando a marca aumenta. \[Namu\] O Fandom registra Explosão Selvagem (estágio 3) e União (estágio 6). \[Fandom\]
- **Herança de alma (영혼계승):** após seis meses de “têmpera”, pode-se passar uma essência a um descendente, uma vez; quem transmite sempre morre. \[Namu\]

### Anões

- Itens numerados rendem 1,5× nas mãos deles, e dicas sobre esses itens passam de geração em geração. \[Namu\]
- Contrato formal com a realeza por arquitetura e metalurgia; juram pelo martelo; o chefe de clã se chama Dumoka. \[Namu\]

### Homens-fera

- Sete tribos (o início da obra falava em cinco). Terra santa fora da cidade, onde adultos podem ficar. Empréstimos de imposto sem juros por até 2 anos. \[Namu\]
- **Feras Espirituais:** três tipos de contrato: invocação (a fera luta junto), fortalecimento (sobe o físico um patamar e dá um elemento permanente) e habilidade (poderes da fera por bênção). As feras crescem com o tempo e com “sangue de fera”; o despertar libera poderes. \[Namu\]

### Elfos

- Cultuam a Árvore do Mundo. Tradição: cada elfo tem de sobreviver sozinho à primeira ida ao labirinto. Empréstimos de imposto sem juros por até 3 anos. \[Namu\]
- **Magia de espírito:** quatro elementos centrais (fogo, água, vento, terra), luz e trevas são raros. Talentosos contratam os quatro. Contratos com Reis Espíritos são raríssimos; Erwen é contratante do nono rei espírito. \[Namu\] O cap. 28 avisa que usar espíritos tem custo. \[cap. 28\]

### Draconianos

- Vivem centenas de anos, não pagam imposto por contribuição numa guerra antiga e são nobreza fundiária em Noumtree. Canela é veneno para o sangue deles. Liderança: Dragão Ancestral, seis anciãos, uma Sacerdotisa do Dragão. \[Namu\]
- **Bênçãos de Dragão (용의 축복):** outras raças podem receber uma, com afinidade e quest oculta. Dragão do Mar: +100 de poder espiritual. Dragão do Vulcão: todas as habilidades +30%. Dragão da Terra: atributos vindos de essências +20%, ou +30% com a peça oculta de Noumtree. \[Namu; Fandom, cap. 202 e 203\]

## Essências (정수)

Essências são o principal eixo de crescimento: uma esfera de luz deixada por monstros que, absorvida, dá atributos, uma habilidade passiva e uma ativa daquele monstro; o número que se pode carregar depende do nível.

### Como funcionam

- **Aparência e absorção:** esfera de luz do tamanho de um punho, flutuando; basta encostar no corpo. \[Namu\] Quem não pode absorver mais vê a esfera atravessar o corpo. \[Namu\]
- **Essência comum:** dá exatamente duas habilidades, uma passiva e uma ativa. \[cap. 44\] A **cor** da essência define qual das ativas possíveis do monstro vem junto (ex.: a ativa Marca do Sacrifício do vampiro exige uma essência amarela; Senhor do Sangue, uma vermelha). \[cap. 44; Namu\]
- **Habilidades “incorporadas” (체화 이능)** costumam ser mais fracas que as do monstro original; habilidades únicas de um indivíduo não são obteníveis. \[Namu\]
- **Duplicatas:** não se absorve essência cuja passiva ou ativa repita uma que já se tem. \[Namu\]
- **Limite por nível:** no nível 1 cabe uma essência, no nível 2 cabem duas; cada nível soma +1. \[cap. 22\] Perder nível por eventos tranca vagas de essência ao acaso. \[Namu\]
- **Taxa de drop:** base de 0,01% para monstros típicos, subindo um pouco com o grau; alguns monstros de grau 3 chegam a 5%. A partir do grau 3, cada monstro tem cinco ou seis cores possíveis, o que torna difícil achar uma cor específica. \[Namu\]
- **Efeitos multiplicam entre si**, por isso personagens de fim de jogo fazem coisas extremas; muitos bônus têm teto (ex.: a ativa Frenesi do Xamã Orc para em 300 de resistência física). \[Namu\]
- Essências podem mudar a personalidade de quem absorve; concentrar-se nas mudanças do corpo durante a absorção, chamado “doma” (길들이기), acelera a adaptação. \[Namu\]
- Atributos como regeneração natural, resistência mágica, resistência física, poder da alma e sensibilidade a mana costumam vir baixos, porque “se desse para empilhá-los, nasceria um monstro”. \[cap. 44\]

### Tipos especiais

| Tipo | Origem | Regra |
| --- | --- | --- |
| Essência de guardião | Guardião de fenda, 33% de chance, cor arco-íris | Atributos base 1,5×; dá todas as ativas do monstro mais a passiva \[cap. 44\]. As de grau 5 ou mais são vistas como essências de “formatura” \[cap. 44; Namu\]. Pode-se absorver a comum e depois a de guardião do mesmo monstro; a comum vira a de guardião \[Namu\]. |
| Essência de senhor de andar | Senhores de andar | Só uma por personagem; grava fundo na alma e não pode ser removida em templo. A Essência do Caos foi avaliada em 4,27 bilhões de pedras. \[Namu\] |
| Essência mutante (변종) | Monstros mutantes, só no subsolo | Mistura habilidades de várias espécies. \[Namu\] |
| Essência personalizada (맞춤형) | Monstro sintético na fábrica da Ilha do Arco-Íris (subsolo 1) | Nome aparece como “????”. O aparelho A define atributos, o B a passiva, o C a ativa (que ainda depende da cor). \[Namu\] |

### Remoção e distribuição

- **Remoção:** só no templo de uma igreja, por sacerdote de nível de bispo (ou por um santo). A primeira custa 5 milhões de pedras e cada uma seguinte custa o dobro da anterior. O rito: nu num espaço branco, com uma adaga azul, cortar os fios de luz que ligam a alma às feras enjauladas; causa fadiga forte. \[Namu\]
- **Divisão numa party:** quem quer a essência paga à party o valor médio avaliado pela guilda; se vários querem, leilão. Se ninguém pode pagar, ela some em 30 minutos. Parties fixas e clãs anotam o valor como dívida. \[Namu\]
- **Conhecimento:** essências de grau 9 podem ser consultadas na biblioteca; informações de grau 8 para cima são compradas na Guilda dos Exploradores. Combinações comprovadas se chamam “segredos” (비전). \[Namu\] Um registro oficial de dados de essência exige dez levantamentos. \[cap. 44\]
- A primeira essência de um tipo vale muito: uma Enguia Abissal foi vendida por 3,2 bilhões de pedras por ser a primeira achada na fenda do 9º andar. \[Namu\]

### Exemplo: essências de Bjorn

| Essência | Grau | Cor | Cap. | Passiva | Ativa(s) | Atributos |
| --- | --- | --- | --- | --- | --- | --- |
| Golem de Cadáver | 7 | Preta | 31 | Fluido Ácido | Explosão de Carne | Força +15, Peso +21 |
| Vampiro (guardião) | 5 | Arco-íris | 44 | Origem das Trevas (resiste à morte enquanto o coração estiver intacto) | Marca do Sacrifício, Vida Eterna, Senhor do Sangue | Força +15, Agilidade +15, Poder da Alma +21 |
| Herói Orc | 5 | Verde | 69 | Caminho dos Heróis | Gigantificação | Força +70, Agilidade +35 |
| Ogro | 3 | Vermelha | 138 | Pele de Ferro | Golpe Giratório | Força +140, Cognição −20 |
| Mantícora | 5 | Amarela | 183 | Hereditariedade | Salto | Apetite +30 |
| Bayon | 3 | — | 244 | Transcendência | — | Poder da Alma +100, Força +25, Visão +25 |
| Storm Gush | 3 | — | 281 | Origem | Olho da Tempestade | Força +90, Agilidade +55 |
| Vol-Herchan | 3 | Verde | 349 | Casca Evolutiva (muda com resistência física 70, 350, 750 e 1.500) | — | Massa Muscular +15, Resistência +30, Visão +20, Agilidade −30 |
| Gachabon | 6 | — | 349 | Retaliação Probabilística | Responsabilidade do Risco | Sexto Sentido +40, Precisão +45, Densidade Óssea +110, Sorte −50, Controle −30 |
| Gigante do Mar Profundo | 3 | Verde | 383 | Célula Primordial | Mergulho da Alma | Força +55, Resistência +40 |

Fonte da tabela: \[Fandom, página Bjorn Yandel\], com os capítulos que ela cita. O cap. 44 traz uma nota do editor sobre um erro de digitação nos atributos do Golem de Cadáver.

### Amostra do catálogo por grau

O Namu lista dezenas de essências por grau. Algumas que mostram o padrão de design (todas \[Namu\]):

- **Grau 9:** Goblin (passiva veneno em armas corpo a corpo; ativa criar armadilha), Gnomo (ativa Unificação, furtividade imóvel num raio de 3 m), Slime (considerada a pior do grau 9).
- **Grau 8:** Golem de Pedra (ativa Repressão, paralisia que cai com qualquer dano), Armadura Viva (ativa Restauração de Emergência, devolve o equipamento ao estado de 5 minutos antes; combina com itens numerados).
- **Grau 7:** Mimic (passiva Ganância, +30% de chance de drop de essência; ativa Depósito do Tesouro, inventário pessoal sem custo de poder da alma).
- **Grau 5:** Troll (Frenesi, Super-regeneração), Lobo-Lâmina Abissal (converte atributos de defesa em ataque).
- **Grau 4:** Guardião de Almas Hausiel (passiva Contrato de Alma: leva ao nível 8 na hora, mas encerra o ganho de experiência).
- **Grau 3:** Morte Senhorial (ativa Imortalidade Momentânea, 1 minuto sem poder usar habilidades).
- **Grau 1:** algumas dão duas passivas e duas ativas, com duas cores; Giltgos (passiva Banquete do Pecado Original, deixa cair uma essência ao matar um humano).

## Atributos, níveis e experiência

A janela de status resume o personagem em três grandes atributos (Corpo, Mente, Habilidade), mais nível, Nível de Item e Índice de Combate; por baixo há dezenas de subatributos com coeficientes, e o combate não se resume a HP e MP.

### Janela de status

- No despertar, Bjorn tinha Corpo 25, Mente 35, Habilidade 1, Nível 1, Nível de Item 24 e Índice de Combate 67. Equipar a arma do rito somou +12 ao Nível de Item e +6 ao Índice. \[cap. 2\]
- No cap. 22: Nível 2, Corpo 46, Mente 36, Habilidade 4, Nível de Item 202, Índice de Combate 136,5. \[cap. 22\]
- “O combate neste jogo não se faz simplesmente com HP e MP”; mesmo com vida cheia, um erro de julgamento mata. \[cap. 1\]

### Subatributos citados

- **Corpo:** força, agilidade, flexibilidade, resistência física, densidade óssea, peso, massa muscular, regeneração natural, resistência (지구력), apetite, tolerância à dor, poder de corte, poder de salto. \[Namu; Fandom\]
- **Sentidos e mente:** visão, audição, olfato, campo de visão, percepção, cognição, sexto sentido, precisão, espírito de luta, força mental, controle, adaptabilidade. \[Namu; Fandom\]
- **Habilidade e magia:** poder da alma (영혼력, o equivalente a MP), regeneração da alma, resistência mágica (항마력), afinidade e resistência elementais, sorte, restauração. \[Namu; Fandom\]
- Cada subatributo tem um coeficiente que escala seu efeito. \[Namu\]
- Limiares importam: o veneno de basilisco tem efeito reduzido pela metade com Corpo 300 ou mais; a Casca Evolutiva muda de forma em resistência física 70, 350, 750 e 1.500. \[Namu; Fandom\]
- Acumular 15 ou mais maldições causa declínio físico permanente se não curadas. \[Namu\]
- **Reputação (명성):** libera a entrada no distrito 1 e quests especiais. **Apoio (지지도):** pesa em liderança e governo. \[Namu\]
- Atributos permanentes também sobem por consumíveis: Líquido Mercurial (+3 resistência mágica), Bênção de Ferro (+3 resistência física), Quartzo de Goblin da Mina Verde (+3 resistência a veneno), cada um sem acumular; pedras de selo da Floresta dos Doppelgängers (+1 resistência mágica, até 5). Entrar pela primeira vez no 5º e no 8º andar dá +20 e +50 de poder da alma. \[Namu\]

### Níveis e experiência

- Monstros dão experiência **só na primeira vez** que se mata aquele tipo. \[cap. 22\]
- **Feitos (공적, “achievements”):** ações que dão experiência e podem se repetir, como abrir o primeiro portal de um andar (+2 de experiência, o equivalente a dois monstros de grau 9). Veteranos que chegam a um limite usam feitos para rompê-lo. \[cap. 22\]
- Cada nível dá +1 vaga de essência e mais poder da alma: +10 no cap. 22 \[cap. 22\]; segundo o Namu, +10 por nível até o 5 e +30 depois. \[Namu\]
- “O poder da alma é baseado no nível.” \[cap. 22\]
- **Tetos:** no jogo sem modificações, nível 11 matando todos os tipos de monstro; num mod pirata com experiência e drop de 10× a 100×, o teto era 30. Subir do nível 7 ao 8 leva em média uns seis anos. \[Namu\]
- Expedições de fim de jogo citam exigências como nível 9 para o Dragão Vermelho. \[Namu\]

## Habilidades, classes e magia

Não há árvore de classes: o papel de cada um sai da raça, das essências absorvidas, do equipamento e de profissões como mago e sacerdote; o próprio jogo “força o jogo em grupo”. \[cap. 44\]

### Fontes de habilidade

- **Essências:** cada uma dá passiva e ativa (ver Essências); ativas consomem poder da alma. \[Namu; cap. 22\]
- **Traços raciais:** aura (humanos), marcas espirituais (bárbaros), Bênção dos Equipamentos (anões), Feras Espirituais (homens-fera), magia de espírito (elfos), Palavra de Dragão (draconianos). \[Namu\]
- **Itens numerados:** cada um tem efeito especial próprio, às vezes com ativa (ver Itens). \[Namu\]
- **Feitiços:** magia comum, magia antiga, magia negra e feitiços sagrados; alguns são restritos em certas áreas. Feitiços têm grau, como o “Memória da Terra” de grau 5. \[Namu\]

### Papéis e profissões

- **Magos:** “a profissão mais forte de Dungeon and Stone, no nome e na prática”; são recurso estratégico de Rafdonia e precisam provar competência para entrar no labirinto. Dentro do labirinto, seguir as instruções do mago é o senso comum. \[cap. 28\]
- **Torre dos Magos (마탑):** torre negra mais alta que o muro, sem janelas por exigência real; magos têm status quase nobre. Escolas: Altemion (feitiços novos), Taruthein (magia dimensional), Dertha e Jakad (portão dimensional para até 30 pessoas, grau 4 ou mais), Sperris (magia espacial, ensina o portão), Ostrin (Memória da Terra), Renman (maldições, liderada pelo mestre da torre). \[Namu\]
- **Sacerdotes:** curam, removem essências (nível de bispo) e são requisitados em parties de fim de jogo. \[Namu; cap. 44\] Paladinos ganham novos poderes por mérito público, concedidos pelo Papa por oração. \[Namu\]
- **Alquimistas:** transmutam pedras mágicas em materiais; muito raros. \[Namu\]
- **Batedor e tanque:** a Floresta dos Goblins exige um batedor, coisa que um bárbaro tanque não faz sozinho. \[cap. 44\]
- **Navegador:** obrigatório no 6º andar. \[Namu\]

### Poderes de “espíritos malignos”

Os jogadores transportados (ver Exploradores) têm, pela comunidade secreta deles, poderes extras como Intenção Assassina (살기) e Telepatia (전언). \[Namu\]

## Monstros e graus

Monstros são graduados de 9 (mais fraco) a 1 (mais forte); o grau define a pedra mágica que deixam, a chance de essência e, em linhas gerais, o andar onde aparecem.

### Escala e referências

| Grau | Exemplos e onde aparecem | Fonte |
| --- | --- | --- |
| 9 | Goblins, gnomos, ghouls, lobos-lâmina do 1º andar; quase todos morrem com um golpe para um bárbaro equipado | \[cap. 21; Namu\] |
| 8 | Deathfiend da Terra dos Mortos (2º andar): ao cair, invoca ghouls com a ativa Chamado dos Mortos; dá até 300 pedras com os ghouls | \[cap. 24\] |
| 7 | Monstros da Cidadela Sangrenta (“nível sete ou menos”); Golem de Cadáver | \[cap. 28, cap. 31\] |
| 5 | Troll, citado como o topo dos andares superiores; Vampiro (guardião da Cidadela Sangrenta) | \[Namu; cap. 44\] |
| 3 | Storm Gush, que no 7º andar exige vários membros de um clã; Ogro | \[Namu; Fandom, cap. 138\] |
| 2 | Gigazerios, gerado pelos raios do 9º andar | \[Namu\] |
| 1 | Dragão Vermelho, guardião do Covil do Dragão Vermelho no 8º andar | \[Namu\] |

### Comportamento e regras

- Deathfiends não perseguem quem sai do território deles; os bandos ficam mais comuns ao longo do dia e a caça se torna inviável a partir do 3º dia. \[cap. 24\]
- No 1º andar, variantes “abissais” de grau 5 dos monstros comuns aparecem em certas condições (ligadas ao personagem Berzak). \[Namu\]
- Monstros mutantes existem só no subsolo. \[Namu\] No 5º andar, monstros renascem de espelhos. \[Namu\] Na Biblioteca do subsolo, livros invocam monstros, e um monstro só aparece depois de já ter sido encontrado. \[Namu\]
- **Criaturas Nativas:** seres altos de pele azul nas ilhas de monstros do subsolo 1, com língua, cultura e exército próprios, que se consideram “humanos”. \[Namu\]
- **Drops:** pedras mágicas e partes do corpo; algumas partes destravam receitas de fabricação. \[Namu\]
- Do 3º andar em diante os monstros crescem em escala. \[cap. 44\]

O Namu tem uma página própria de monstros (설정/몬스터) que não carregou durante a pesquisa; a tabela acima foi montada a partir de outras páginas e capítulos.

## Itens e equipamentos

Equipamento tem Nível de Item e Índice de Combate, e o metal define o patamar; acima disso ficam os itens numerados, únicos e com efeitos próprios, que só saem de guardiões de fenda.

### Metais e patamares

| Patamar | Metais | Observações |
| --- | --- | --- |
| 1 | Aço | Preço de armas segue o teor de aço, não o nível de forja \[cap. 21\]. |
| 2 | Lythinium (Ryteanium) | “Duas vezes mais leve e duro que o aço comum”; normalmente para exploradores do 4º andar \[cap. 47\]. |
| 3 | Irídio, osso de troll | \[Namu\] |
| 5 | Mithril, adamantium | Bárbaros conseguem usar armadura de adamantium \[Namu\]. |
| 6 | Miscium, Arc (Arcra), madeira da Árvore do Mundo | Só draconianos trabalham o Arcra, produzido uma vez por ano num ritual \[Namu\]. |

### Nível de Item e preços observados

| Item | Efeito no status | Preço | Cap. |
| --- | --- | --- | --- |
| Escudo da Terra Santa (aço) | Nível de Item +24, Índice +6 | — | 2 |
| Maça | Nível de Item +85 | 250 mil pedras pedidas, 220 mil pagas | 21 |
| Meia-armadura | Nível de Item +57 | 360 mil | 21 |
| Elmo | Nível de Item +47 | 170 mil, três dias para fazer | 21 |
| Peitoral de lythinium | Nível de Item +270, Índice +67,25 | \~1,91 milhão | 47 |
| Escudo de titânio | Nível de Item +315, Índice +79 | 2,1 milhões | 47 |
| Mochila expansível (espaço grau 8) | Mais de 3× o tamanho de uma mochila extragrande | 2,5 milhões | 47 |
| Máscara Dourada | 5 usos | 500 mil | 45 |
| Pedra de Mensagem | Raio de \~300 m | — | 10 |

Fonte: capítulos indicados e \[Fandom\]. A mochila expansível tem três encantamentos possíveis; sem o de retirada individual, só se tira o último item guardado. \[cap. 47\]

### Itens numerados (넘버스 아이템)

- Únicos, com efeitos especiais, obtidos só de guardiões de fenda. \[Namu\] A Ilha do Tesouro no 6º andar tem Mimics que também podem deixá-los cair. \[Namu\]
- **Faixas pelo número:** Triplos (100 a 999), Duplos (10 a 99), Simples (1 a 9), Secretos (números desconhecidos) e Amuletos (só um faz efeito por vez). Alguns são “legado”. \[Namu\] Quanto menor o número, mais raro e forte. (dedução pelo padrão das faixas)
- Anões os usam com 1,5× de eficiência; a essência da Armadura Viva combina com eles. \[Namu\]
- **Exemplo:** nº 87, Moedor Demônico de Kraul: +500% de dano de habilidades de armas contundentes, custo de poder da alma pela metade e +50% de penetração de armadura. \[Fandom, cap. 302\]
- O “Compêndio das Relíquias” (유물 총해록) descreve centenas de itens numerados e é considerado bem preciso. \[Namu\]

### Conjuntos, consumíveis e peças ocultas

- **Conjuntos:** peças que funcionam juntas, como os conjuntos Sirian e Aegis. \[Namu\]
- **Consumíveis:** pergaminhos (inclusive de teleporte), poções de vários graus, elixires, poções de recuperação de memória, água benta (dano extra contra monstros malignos até se esgotar). \[Namu\] A Bênção de Lete apaga de uma hora a uma vida de memória e não afeta espíritos malignos. \[Namu\]
- **Peças ocultas (히든 피스):** segredos que mudam a dificuldade de um trecho. Exemplos: Necronomicon e Lágrima da Deusa (citados no “Registro das Fendas III” sobre a Cidadela Sangrenta) \[cap. 44\]; Pedra da Ressurreição (revive até duas pessoas), Gema do Equilíbrio de Essências (troca essências). \[Namu\]
- **Tesouros da Criação (창세보구):** seis relíquias indestrutíveis, uma por raça, exigidas para abrir o Portão do Abismo no 10º andar. Foram roubadas todas no mesmo dia, o do rito de maioridade de Bjorn. \[Namu\]
- **Água mágica:** pedra mágica moída dissolvida em água, material quase obrigatório de fabricação. \[Namu\]

## Economia: pedras mágicas e impostos

A moeda é a “pedra” (스톤), lastreada nas pedras mágicas (마석) que os monstros deixam; elas também viram comida, água e metal pelas mãos dos alquimistas, então a cidade inteira depende do labirinto. \[Namu\]

### Preços e valores de referência

| Item | Valor | Fonte |
| --- | --- | --- |
| Pedra mágica de grau 9 | \~20 pedras, o preço de um pão-pedra | \[cap. 24\] |
| Pedra mágica de grau 8 | \~100 pedras | \[Namu\] |
| Refeição numa estalagem | \~300 pedras | \[cap. 24\] |
| Carruagem de 10 lugares | 500 pedras; bárbaros pagam dois lugares | \[cap. 47\] |
| Busca de item na casa de câmbio | 3.000 pedras por busca | \[cap. 47\] |
| Magia de vínculo na guilda (registro de dois exploradores de grau 9) | 15.000 pedras; o custo sobe com o grau | \[cap. 22\] |
| Primeira marca espiritual de bárbaro | 800 mil pedras no cap. 21 (150 mil acima do jogo); o Namu lista 550 mil | \[cap. 21; Namu\] |
| Primeira remoção de essência | 5 milhões, dobrando a cada vez | \[Namu\] |
| Essências de grau 5 ou mais | dezenas de milhões; essências de guardião do 5º andar, centenas de milhões | \[Namu\] |
| Transporte militar | \~1 milhão por viagem | \[Namu\] |

### Ganhos observados de Bjorn

| Incursão | Ganho | Cap. |
| --- | --- | --- |
| 1ª | 1.403.520 pedras | 18 |
| 2ª | \~6,61 milhões (inclui 5 milhões de acerto da guilda e 230 mil da casa de câmbio) | 47 |
| 3ª | 8,55 milhões, 7,65 milhões após despesas | 73 |
| 4ª | \~780 mil de lucro | 88 |
| 5ª | 790 mil de recompensa | 89 |

Fonte: \[Fandom, página Bjorn Yandel\] e \[cap. 47\]. Setenta deathfiends num dia renderam mais de 20 mil pedras à party. \[cap. 24\]

### Impostos

- A partir dos 20 anos, todo morador paga imposto; não pagar é punido com a morte. \[cap. 3\]
- Não humanos pagam \~700 mil pedras no primeiro ano e \~800 mil no segundo, quando também começam taxas de câmbio. \[Namu\] O cap. 47 diz que a alíquota é relativamente baixa para novatos. \[cap. 47\]
- Isenções e descontos: humanos têm 20 anos de redução ao ter um filho, bárbaros 2 anos; ferreiros anões têm desconto; elfos e homens-fera recebem empréstimos sem juros; draconianos não pagam; sacerdotes e paladinos são isentos. \[Namu\]

### Mercados e câmbio

- A casa de câmbio paga conforme o grau do explorador. \[Namu\]
- Leilão do Céu (lances livres), mercado negro por teleporte. \[Namu\]
- Na comunidade secreta dos jogadores transportados circula uma moeda própria, o GP: 100 mil GP valem cerca de 2 milhões de pedras. \[Namu\]

## Religião, nobreza e instituições

O poder se divide entre a realeza (que guarda essências e itens numerados e esconde segredos do labirinto), cerca de mil casas nobres, as igrejas, a Torre dos Magos e a Guilda dos Exploradores.

### Realeza e nobreza

- A realeza governa do palácio central, guarda grandes estoques de essências e itens numerados, e o rei quase nunca aparece. Parece esconder verdades sobre o veneno de Bipron, o “combustível” do labirinto e o mundo exterior. \[Namu\]
- Cerca de mil casas nobres; menos de 100 condes. Não humanos raramente viram nobres; Bjorn foi o primeiro em 600 anos e o primeiro bárbaro. \[Namu\]
- Privilégios: só a lei nobre se aplica a eles, até três concubinas, acesso a Noumtree. Duelos são legais; fingir ser nobre é crime capital; invocar “senhores de criaturas” sem autorização é punido duramente. \[Namu\]

### Igrejas

- **Igreja das Três Divindades (삼신교):** sacerdotes e paladinos são isentos de imposto. As igrejas tratam os seres de outro mundo como malignos. \[Namu\]
- **Grandes templos (대신전):** um por fé; curam e removem essências. \[Namu\]
- Paladinos recebem poderes novos por mérito público, concedidos pelo Papa por oração. \[Namu\]
- Crianças humanas aprendem a ler nos templos, então o título de sacerdote pesa muito entre humanos. \[Namu\]
- Cultos raciais: Behel-laa (bárbaros), Árvore do Mundo (elfos), divindades guardiãs das tribos (homens-fera), templo do dragão (draconianos). \[Namu\]

### Guilda dos Exploradores

- Promove exploradores, publica quests e recompensas, informa sobre monstros e essências e coordena ajuda em desastres. Tem 13 chefes regionais sob chefes de filial e um mestre da guilda; prisões no subsolo. \[Namu\]
- Gradua exploradores só pela média de grau das essências, ignorando sinergia. \[Namu\] O cap. 22 diz que o grau é medido “pela quantidade total de essência gravada na alma”. \[cap. 22\]
- Membros são obrigados a usar um gravador de vídeo. \[cap. 44\]
- A guilda paga acertos (5 milhões de pedras a Bjorn no cap. 47). \[cap. 47\]

### Torre dos Magos e outros

- Ver Habilidades, classes e magia para as escolas da Torre. \[Namu\]
- **Caçadores de espíritos malignos (악령사냥꾼):** polícia secreta que identifica os jogadores transportados. A realeza reconheceu os espíritos malignos e os marcou para exterminação por pressão dos magos. \[Namu; cap. 28\]
- **Noark (노아르크):** facção que caça nos andares 7 e 8 e percorre fendas do 8º andar; seus exploradores têm regras próprias (caçadores de dragão não podem remover essências). Três dos dez maiores clãs foram destruídos em Noark. \[Namu\]

## Exploração, morte e sobrevivência

A morte é permanente, não há saída antes do fim da janela do andar e o maior perigo costuma ser outro explorador; sobreviver depende de água, luz, turnos de vigia e de quem se leva junto.

### Morte

- No jogo original, quando o personagem morria, era preciso recomeçar do zero. \[cap. 1\] No mundo da obra também não há reinício. \[Namu\]
- Quem morre não volta para a cidade: itens e corpo ficam no labirinto, a menos que alguém os tire com magia de distorção. \[Namu\]
- Ressurreição só por peças raras, como a Pedra da Ressurreição (até duas pessoas, com condições estritas). \[Namu\]
- Mesmo exploradores de alto grau morrem de um único golpe crítico. \[Namu\]

### Regras de sobrevivência observadas

- **Fome:** o jogo tem sistema de saciedade, ativo só dentro do labirinto. \[Namu\]
- **Água:** na Terra dos Mortos, a única água vem de flores-cadáver, que só florescem a partir do dia seguinte à chegada. \[cap. 24\]
- **Luz:** escadas e corredores engolem luz; tochas ficam quase invisíveis a \~10 m. \[cap. 24\]
- **Vigia:** a party reveza turnos de três horas. \[cap. 24\]
- **Tamanho da party:** descer mais fundo exige no mínimo quatro pessoas. \[cap. 47\] Decisões de time são por maioria; não se confia em companheiros que não sejam parentes de sangue (conselho de uma personagem). \[cap. 28\]
- **Companheiros NPC** são essenciais para progredir, mas podem trair, sobretudo os recém-conhecidos. \[cap. 1; Namu\]
- Exploradores do 1º andar são na maioria “pobres coitados sem equipamento adequado”. \[cap. 28\]

### Saqueadores (약탈자)

- Caçam outros exploradores pelo equipamento em vez de caçar monstros, muitas vezes de tocaia nos portais. \[cap. 24; Namu\]
- Pela lei, seriam condenados à morte ao voltar à cidade, mas na prática a punição quase não acontece: de fora ninguém vê o que se passa no labirinto, a não ser que alguém denuncie. Existem meios mágicos de distinguir verdade e mentira. \[cap. 24\]
- O Juramento do Explorador obriga exploradores de grau alto a ajudar em desastres. \[Namu\]

### Calendário de uma incursão (1º andar)

1. O portal abre na praça e fecha em minutos. \[cap. 3\]
2. Chegada em ponto aleatório do andar. \[Namu\]
3. Caça, busca pelo portal do andar seguinte (cerca de um dia com bússola) e chance de fenda a partir do 3º dia. \[Namu; cap. 28\]
4. Fim das 168 h: o labirinto expulsa todos, que reaparecem na cidade ao meio-dia do dia seguinte. \[Namu\]
5. Um mês na cidade: venda de pedras e itens, compra de equipamento, impostos. No cap. 21, faltavam \~24 h para a nova abertura. \[cap. 21\]

## Exploradores, clãs e jogadores transportados

Exploradores recebem grau de 9 a 1 pela soma das essências, organizam-se em parties e clãs, e alguns deles são, em segredo, jogadores do nosso mundo presos em corpos nativos.

### Graus de explorador

- Grau medido pelo total de essência gravado na alma. Registro inicial de Bjorn e Ainar: grau 9. \[cap. 22\] No cap. 47, um oficial da guilda o trata como grau 7. \[cap. 47\]
- Escala: 9 o mais baixo, 6 intermediário, 5 avançado, 4 de elite, 2 perto do mais forte. Graus de equipe valem do 6 para cima. \[Namu\]
- O grau afeta custos (a magia de vínculo fica mais cara) e o câmbio. \[cap. 22; Namu\]

### Parties e clãs

- Clãs exigem registro na guilda; do grau 4 para cima há benefícios. Sair sem pagar a taxa pode gerar retaliação. Clãs grandes priorizam magos capazes de abrir portões dimensionais. \[Namu\]
- Clãs controlam territórios de caça e podem receber da realeza o direito de controlar zonas do labirinto. \[Namu\]
- Os “Dez Maiores” clãs caíram a quatro depois de três serem destruídos em Noark. A Aliança de Cristal (수정 연합) se dissolveu depois de se voltar contra estranhos. \[Namu\]
- “Geração de Ouro” (황금 세대): era de grandes expedições encerrada por um colapso dimensional. \[Namu\]

### Jogadores transportados (“espíritos malignos”, 악령)

- Pessoas de outro mundo que possuem nativos. Os nativos os chamam de espíritos malignos e os executam quando descobertos. \[Namu\] O chefe bárbaro executa um jovem por isso logo no cap. 2. \[cap. 2\]
- O corpo possuído sempre tem 20 anos. \[Namu\]
- Comunidade secreta online acessada por uma pílula, com moeda paga e poderes extras; teve um “conselho da mesa redonda” mensal, depois fechado e reaberto como “Rafdonia Busters”. \[Namu\]
- No jogo original, a comunidade de jogadores se chamava “Stone Eyes” (스톤 아이벤) e o protagonista escrevia guias lá com o apelido “elfnuna”. \[Namu\]
- Bárbaros são impopulares entre os transportados: fracos como protagonistas, entram no labirinto logo após receber uma arma e a maioria morre cedo. \[Namu\]

### Registros e livros do mundo

- **Registro das Fendas (균열 총해록):** série de volumes; o III descreve a Cidadela Sangrenta. \[cap. 44; Namu\] Autor citado no Namu: Auril Gavis, com papel de cerca de 150 anos atrás.
- **Compêndio das Relíquias:** centenas de itens numerados. **Compêndio dos Senhores:** como nasceram os senhores de andar. **Compêndio das Essências Inferiores:** graus 7 a 9. \[Namu\]
- **Pedra-fragmento de registro (기록의 파편석):** leva ao passado; a linha do tempo não muda pelo que se observa, e a pedra devolve o usuário ao fim da tarefa. \[Namu\]

## Incertezas, contradições e lacunas

A maior parte do compêndio vem do Namu Wiki, que quase não cita capítulos; os fatos com \[cap. N\] foram conferidos no texto, o resto merece conferência antes de virar regra de design.

- **Preço da marca espiritual:** o cap. 21 cobra 800 mil pedras pelo estágio 1 (“150 mil a mais que no jogo”); o Namu lista 550 mil. O Namu também diz que Bjorn seguiu a Alma das Armas, enquanto o cap. 21 mostra a “Marca Imortal” (regeneração natural muito aumentada, Corpo +20) como seu primeiro estágio.
- **Recarga das fendas:** o protagonista diz mínimo de 3 ciclos e típico de 5 a 6 \[cap. 27\]; o Namu diz 4 a 5, garantido em 8.
- **Direções do 1º andar:** o próprio Namu registra que o começo da obra trocou oeste e sul.
- **“Level” na tradução:** o cap. 44 diz que Bjorn é “level 9” e o vampiro “level 5”, o que pelo contexto é grau, não nível. Confira sempre qual escala um número usa.
- **Enguia Abissal de 3,2 bilhões:** o Namu a lista no grau 9 e ao mesmo tempo como a primeira essência da fenda do 9º andar; pode ser confusão entre grau e andar.
- **Número de tribos de homens-fera:** cinco no início, sete depois (correção feita pelo autor).
- **Essência personalizada e Bênção de Lete:** o Namu registra erros de continuidade apontados por leitores.
- **Teto de nível 11:** vem do Namu, sem capítulo; o Fandom não dá nível numérico para Bjorn.
- **Tempo de fechamento dos andares 8 a 10:** não encontrado.
- **Taxa de conversão de pedras mágicas de graus 7 a 1:** não encontrada; só grau 9 (\~20) e grau 8 (\~100).
- **Página de monstros do Namu** e a maior parte do **Fandom** em inglês não carregaram (só a página de Bjorn Yandel); a lista de monstros por grau está incompleta.
- **Desvio de cronologia:** o autor admitiu ter perdido os arquivos de cenário, então números de capítulos tardios (status, datas) podem se contradizer.
- **Numeração de capítulos:** os capítulos citados são da tradução em inglês (802 capítulos); a numeração coreana pode diferir.

## Fontes consultadas

- [Namu Wiki: 게임 속 바바리안으로 살아남기](https://namu.wiki/w/%EA%B2%8C%EC%9E%84%20%EC%86%8D%20%EB%B0%94%EB%B0%94%EB%A6%AC%EC%95%88%EC%9C%BC%EB%A1%9C%20%EC%82%B4%EC%95%84%EB%82%A8%EA%B8%B0) e as subpáginas [설정](https://namu.wiki/w/게임%20속%20바바리안으로%20살아남기/설정), [설정/미궁](https://namu.wiki/w/게임%20속%20바바리안으로%20살아남기/설정/미궁), [설정/정수](https://namu.wiki/w/게임%20속%20바바리안으로%20살아남기/설정/정수), [설정/종족](https://namu.wiki/w/게임%20속%20바바리안으로%20살아남기/설정/종족)
- [Fandom: Bjorn Yandel](https://surviving-the-game-as-a-barbarian.fandom.com/wiki/Bjorn_Yandel)
- [Novel Updates: Surviving the Game as a Barbarian](https://www.novelupdates.com/series/surviving-the-game-as-a-barbarian/)
- Capítulos da tradução lidos no Roliascan: [1](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch1-176097/), [2](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch2-176099/), [3](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch3-176101/), [21](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch21-176140/), [22](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch22-176142/), [24](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch24-176147/), [27](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch27-176154/), [28](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch28-176156/), [44](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch44-176188/), [47](https://roliascan.com/read/surviving-the-game-as-a-barbarian-novel/ch47-176194/)

## Brimir e o equivalente em Dungeon and Stone

**Qual Brimir.** O nome Brimir não aparece na obra: não está nas páginas da Namu de cenário e de personagens, no TV Tropes nem na Fandom (os nomes mais próximos são Brior e Bwellin, sem relação). Fora da obra, há dois jogos com esse nome:

- **Brimir: Pilgrimage to the Heart** (MIMIR, Steam, lançado em 05/08/2026, interface em inglês e coreano). É quase certamente o que se quer dizer aqui, porque copia de perto a estrutura de Dungeon and Stone. \[Steam\]
- **Chronicle of Brimir: Mimir’s Cave** (a.z.bako, Steam, 25/02/2026). Roguelike de cartas com 100 andares, ambientado no romance próprio “The Chronicles of Brimir: Fate Consumed by the Stone”. Mecânicas: 5 Pedras Mágicas que definem o estilo, zonas Seguras, de Mudança e de Perigo, até 3 habilidades supremas, cartas de maldição a partir do andar 31, 11 companheiros, 134 cartas e 112 monstros. A semelhança com DS se limita a andares, pedras e bestiário. \[Steam\]

**Ligação com a obra.** Nenhuma fonte oficial liga Pilgrimage to the Heart ao romance. A página do jogo não cita a obra. Um jogador perguntou no fórum da Steam (12/09) se o jogo é inspirado em Surviving the Game as a Barbarian, citando “a experiência de uma vez só, as runas e o cronômetro da masmorra para voltar à cidade”; nenhuma resposta do desenvolvedor aparece. \[Steam, comunidade\] A tabela abaixo é, portanto, uma comparação (dedução de fã), não uma adaptação confirmada.

### Premissa

Você é um peregrino com um machado que escala o cadáver do gigante Brimir até o coração, nas nuvens. Ação lateral 2D com morte permanente. Labirintos gerados por procedimento dentro de um RPG longo, em que uma build cresce por dezenas de horas; o desenvolvedor diz que não é um roguelike de partidas curtas. Controles: mover, atacar, bloquear e quatro habilidades. \[Steam\]

### Mecânicas de Brimir e o equivalente em DS

| Mecânica de Brimir | Como funciona em Brimir | Equivalente em Dungeon and Stone | Fonte de Brimir |
| --- | --- | --- | --- |
| Runas de monstros | Ao derrotar um monstro você pode absorver a runa dele. São 414 runas. Ex.: Sangue dos Campos de Neve, de Isvar do Frio Amargo, chefe do 1º andar. | Essências: o explorador absorve a essência que o monstro deixa e ganha atributos e habilidades dele. Ver a seção Essências. | \[Steam\] |
| Espaços de runa = nível | Você tem tantos espaços de runa quanto o seu nível e escolhe quais manter. | Espaços de essência limitados pelo nível do explorador. Ver Essências e Atributos, níveis e experiência. | \[Steam\] |
| Experiência de uma vez só | Citado por jogador como traço em comum com a obra; a página não detalha. | Ver Atributos, níveis e experiência. (não confirmado) | \[Steam, comunidade\] |
| Bestiário e pesquisa de runas | Mostram que monstro deixa qual runa e os valores ocultos. Nunca se perdem ao morrer. | O conhecimento de jogador de Bjorn sobre monstros e essências, vindo do jogo original. (dedução de fã) | \[Steam\] |
| Morte permanente | Quando o peregrino morre, ele acabou. Perdem-se nível, marcas, ouro guardado e equipamento. | Morte permanente do personagem em DS e do explorador no mundo da obra. Ver Exploração, morte e sobrevivência. | \[Steam\] |
| Herança na morte | No momento da morte você escolhe algumas runas e relíquias para a próxima vida. Mortes mais fundas permitem levar mais. | Sem equivalente direto na obra. (dedução de fã) | \[Steam\] |
| Trilha do peregrino | Progresso permanente entre vidas: aumenta quantas runas você leva e guarda sua reputação com a Torre dos Magos e o Templo. | Sem equivalente direto. A Torre dos Magos e o Templo existem em Rafdonia. Ver Religião, nobreza e instituições. | \[Steam\] |
| Andares do corpo | A página fala em sete andares, cada um uma parte do corpo com ecologia própria. Patches depois abriram os andares 9 (“The Parted Shallows”) e 10 (“Right Atrium”, no coração). | Os 10 andares do labirinto de DS. Ver Estrutura do mundo. | \[Steam\]; \[Steam, patch v3007 e v3020\] |
| Fendas e guardiões | 25 fendas pelo corpo, cada uma com um guardião. Nos patches, as fendas se chamam Scars (ex.: Estrada do Sangue Estancado, guardião Kaldris, o Executor do Gelo, com 8 runas e 4 Numeros). | Fendas com guardiões. Ver Fendas e guardiões. | \[Steam\]; \[Steam, patch v1561\] |
| Penalidade de zona | Cada zona tem uma penalidade, mostrada fixa no canto superior esquerdo, inclusive dentro das fendas. Ex.: cura recebida reduzida, frio mais forte, condição drenando mais rápido. | Ambientes de andar e de fenda com efeitos próprios. (dedução de fã) | \[Steam, patch v1561\] |
| Maré de sangue e cronômetro | Uma maré de sangue sobe e varre você para fora se você demorar. O jogador cita um cronômetro da masmorra para voltar à cidade. | Janela de abertura do labirinto: ao fechar, quem está dentro é expulso para a cidade. Ver Estrutura do mundo. | \[Steam\]; \[Steam, comunidade\] |
| Saídas | Até o patch v3020, só se saía pelo cronômetro ou por uma Pedra de Retorno. Agora também se volta a pé do andar 10. Equipamento de retorno é de uso único. | Pedra de retorno e saída pelo fechamento do labirinto. | \[Steam\]; \[Steam, patch v3020\] |
| Hidden Reach | Antes chamado Boundary World (Mundo de Fronteira). Áreas escondidas, separadas das fendas no bestiário. | Campos ocultos. Ver Estrutura do mundo. (dedução de fã) | \[Steam, patch v1561\] |
| Numeros | Peças numeradas com raridade Comum, Rara e Lendária, que caem de guardiões, com garantia após 60 abates. | Itens numerados. Ver Itens e equipamentos. (dedução de fã) | \[Steam, patch v3016\] |
| Graus de monstro | O patch v3007 fala em monstros de grau 1 a 3. | Graus de monstro. Ver Monstros e graus. | \[Steam, patch v3007\] |
| Pedras de alma | Usadas em oferendas em santuários; guardar uma no andar 10 preserva o progresso. | Pedras mágicas, usadas como recurso e moeda. (dedução de fã, fraca) | \[Steam, comunidade\]; \[Steam, patch v3020\] |
| Companheiros lendários | Até 5, um por vez. Você não os controla: monta cada um com equipamento, runas, laços e despertares. Ficam na cidade entre vidas. Herdam 3 runas, até 5 conforme a trilha. | Companheiros e membros de grupo de Bjorn; o despertar existe na obra. (dedução de fã) | \[Steam\]; \[Steam, patch v1561\] |
| Fuga difícil | A porta dimensional de um companheiro leva uns 10 segundos e quebra se você for atingido. Fugir é um luxo. | Magia de fuga e pergaminhos de retorno com conjuração interrompível. (não confirmado) | \[Steam\] |
| Rancor | O andar onde você morreu marca os inimigos que o feriram. Vencê-los recupera o que se perdeu. Só um rancor por vez, e ele some sozinho. | Sem equivalente na obra. | \[Steam, patch v1561\] |
| Percepção | Atributo; muito alto, revela um Supremo Elixir de Gelo escondido numa fenda. | Atributos de percepção e sentidos dos exploradores. Ver Atributos. (não confirmado) | \[Steam, patch v1561\] |
| Bloqueio | Bloquear para 50% do dano mágico, subindo 5 pontos por segundo até +25 em cinco segundos. | Sem regra equivalente descrita na obra. | \[Steam, patch v3020\] |

### O que Brimir não descreve

A página e as notas de atualização não detalham economia, lojas, tipos de equipamento nem a lista completa de facções. Por isso não há como comparar com as seções Economia e Itens além do que está na tabela. Um guia em coreano na comunidade da Steam ("브리미르 던전 진행 & 룬 세팅 종합 가이드") trata de progressão e runas, mas o conteúdo não pôde ser lido.

### Incertezas sobre Brimir

- Não há confirmação de que Brimir seja inspirado na obra. A semelhança é forte, mas é dedução.
- O número de andares mudou com atualizações: a página diz sete, os patches citam andares 8, 9 e 10. A página da Steam lida é uma cópia de 01/11/2026.
- Os nomes em português na tabela são traduções minhas dos termos em inglês do jogo.
- As equivalências marcadas como dedução de fã comparam a função da mecânica, não o nome.

### Fontes sobre Brimir

- Steam, Brimir: Pilgrimage to the Heart: https://store.steampowered.com/app/4958780/Brimir_Pilgrimage_to_the_Heart/
- Comunidade da Steam do jogo: https://steamcommunity.com/app/4958780
- SteamDB, notas do patch v1561: https://steamdb.info/patchnotes/25252465/
- Steam, Chronicle of Brimir: Mimir’s Cave (por busca na web)
