# Controle remoto: quem transmite dá mouse e teclado a quem assiste

Data: 2026-12-18 · Status: rascunho para aprovação

## Revisão de 2026-12-19: quem transmite escolhe

Depois do teste ao vivo, o usuário inverteu o fluxo. Esta seção vale acima do resto do
documento onde os dois divergem.

- **Não existe mais pedido.** Saem "Pedir controle", o aviso "Fulano quer controlar seu
  PC", Permitir/Recusar, a trava de 1 s, o estado `pending`, a expiração de 30 s e o som de
  bater na porta.
- **Quem transmite dá o controle pela lista de espectadores** ("Na sala"). Ao lado de
  cada pessoa que assiste a live dele pela Janja desktop aparece "Dar controle". Para
  quem já está no controle, o botão vira "Tirar controle".
- **Começa na hora.** O espectador escolhido não precisa aceitar. O player dele mostra
  "Você recebeu o controle do PC" e o botão "Soltar controle".
- Dar o controle a outra pessoa tira de quem tinha.
- Continuam iguais: a barra "Fulano está controlando seu PC · Ctrl+Alt+Esc corta" com
  "Tomar de volta", o Ctrl+Alt+Esc, a área limitada ao que é transmitido, o limite de
  240 eventos/s e a soltura de teclas.

Protocolo novo:

| Mensagem | Direção | O quê |
|---|---|---|
| `grant-remote-control { userId }` | presenter → relay | Dar controle. O relay só aceita do socket presenter daquele slot e só para uma conexão verificada (Janja), não oculta, que assiste aquele slot. Senão responde `ended/unavailable` só ao presenter. |
| `remote-control-state { slot, state: "active" \| "ended", userId, reason? }` | relay → os dois | `reason`: `released`, `left` ou `unavailable`. |
| `RoomViewer.canControl` / `inControl` | relay → lista | Marcam quem pode receber o controle da live que assiste e quem está com ele. |

O app de quem transmite continua conferindo por conta própria: só ativa o injetor para
quem ele mesmo escolheu naquela live (`remote/consent.rs`).

## Por quê

Quem está transmitindo pela Janja quer poder deixar um amigo que está assistindo mexer
no PC dele: ajudar a configurar algo, mostrar onde clicar, jogar uma partida casual
juntos. Hoje o amigo só consegue dizer "clica ali". O pedido original do usuário foi
"permitir quem tá transmitindo dar acesso ao PC para alguém que tá assistindo".

## Decisões do usuário

- **Só a Janja desktop pede controle.** O player Rust (`desktop-rs/`) ganha o botão. A
  Activity, a aba do navegador e o PWA do celular não mudam.
- **Mouse e teclado.** Clique, arrastar, rolagem e digitação.
- **Só a área transmitida.** Numa live de monitor, as coordenadas vão para aquele
  monitor. Numa live de janela, vão para aquela janela e nunca caem fora dela.
- **Transporte: mensagens de controle JSON pelo relay** (abordagem 1, abaixo).

## Objetivos

- O viewer clica em "Pedir controle" no player. Quem transmite vê "Fulano quer controlar
  seu PC" com Permitir/Recusar. Nada acontece sem esse sim.
- Enquanto o controle está ativo, uma barra fica sempre visível no PC de quem transmite,
  com "Fulano está controlando seu PC" e o botão "Tomar de volta".
- Ctrl+Alt+Esc no PC de quem transmite corta o controle na hora, com qualquer janela em
  foco.
- Só uma pessoa controla por vez.
- O controle acaba sozinho quando a live encerra, o viewer sai da live ou troca de live,
  ou qualquer uma das conexões cai.

## Fora do escopo

- Pedir controle pela Activity, pelo navegador ou pelo celular.
- Live que sai do navegador (present.html): o navegador não injeta input, então essas
  lives não anunciam o recurso e o botão não aparece.
- Controle sem live ativa, ou fora da área transmitida.
- Área de transferência, transferência de arquivos, áudio do microfone de quem controla.
- Latência de jogo competitivo. O input pega o mesmo caminho do vídeo pelo relay.

## O que seria um fracasso mesmo funcionando

- Algum input chega ao PC sem um "Permitir" explícito dado naquela live, para aquela
  pessoa.
- Quem transmite não consegue tirar o controle na hora (barra escondida, atalho
  engolido, tecla ou botão do mouse que fica preso depois do corte).
- Um terceiro na sala consegue injetar input passando pelo relay.

## Abordagens consideradas

1. **JSON pelo canal de controle do relay (escolhida).** Reaproveita o canal que já
   carrega `play-alert` e `set-app-audio-disabled`. O relay guarda quem tem o controle de
   cada live e é o porteiro do repasse. O custo é baixo: mouse a 60 movimentos por
   segundo dá uns 5 KB/s. Os testes saem fáceis em vitest.
2. **Frame binário novo (`FrameType.Input`).** Fica mais compacto, mas muda o
   decodificador de frames do relay e de todos os clientes para economizar poucos KB/s.
   Descartada.
3. **Conexão direta entre os PCs (WebRTC/UDP).** Tem a menor latência, mas exige NAT
   traversal, puxa uma dependência pesada e cria um caminho que o relay não vigia.
   Descartada.

## Restrições e limitações (vão para o usuário e para a nota da release)

- O Windows não aceita input injetado na tela do UAC, na tela de bloqueio nem no
  Ctrl+Alt+Del.
- Jogos com anticheat (Vanguard do LoL/Valorant, por exemplo) costumam ignorar ou punir
  input injetado.
- Janelas de apps rodando como administrador ignoram input de um app sem admin (UIPI).
  A Janja não roda como admin.
- Do lado de quem controla, a tecla Windows e atalhos do sistema (Alt+Tab, Ctrl+Alt+Del,
  Win+D) ficam no PC de quem controla e não são repassados.

## Protocolo (`shared/src/protocol.ts`)

Mensagens novas em `ControlMessage`, todas no canal de controle JSON:

| Mensagem | Direção | Conteúdo |
|---|---|---|
| `start-presenting.remoteControl?: boolean` | presenter → relay | A live aceita pedidos de controle. Só a Janja desktop manda `true`. |
| `StreamInfo.remoteControl?: boolean` | relay → todos | Repassa o que veio acima, para o player decidir se mostra o botão. |
| `request-remote-control { slot }` | viewer → relay | Pede controle da live naquele slot. |
| `remote-control-requested { userId, name }` | relay → presenter | Alguém pediu. `name` vem resolvido pelo relay, como na lista de viewers. |
| `answer-remote-control { userId, allow }` | presenter → relay | Permitir ou Recusar aquele pedido. |
| `release-remote-control` | presenter → relay ("Tomar de volta", atalho) e viewer → relay ("Soltar controle") | Encerra o controle ou cancela o pedido pendente de quem manda. |
| `remote-control-state { slot, state, userId?, name?, reason? }` | relay → presenter e → quem pediu | `state`: `"pending"`, `"active"` ou `"ended"`. `reason` quando termina ou é recusado: `"denied"`, `"busy"`, `"released"`, `"left"`, `"expired"`, `"unavailable"`. |
| `remote-input { event }` | viewer → relay → presenter | Um evento de input (abaixo). O relay só repassa se quem mandou tem o controle ativo daquela live. |

Evento de input (`RemoteInputEvent`), com coordenadas normalizadas de 0 a 1 sobre a imagem
transmitida:

- `{ t: "move", x, y }`
- `{ t: "button", button: "left" | "right" | "middle", down: boolean, x, y }`
- `{ t: "wheel", dx, dy }`: em "linhas" (deltas do egui convertidos), com teto por evento
- `{ t: "key", key: string, down: boolean }`: o nome da tecla no egui (`Key::name()`),
  para teclas que não produzem texto: Enter, setas, Backspace, Tab, Esc, F1 a F12,
  Home/End, Delete, PageUp/PageDown, letras e números quando há Ctrl ou Alt
- `{ t: "text", text: string }`: o texto digitado (inclui acento e ç), até 32 caracteres
- `{ t: "modifiers", ctrl, shift, alt }`: o estado das teclas modificadoras quando ele muda

`shared` exporta um validador `isRemoteInputEvent(value)`, usado pelo relay. Ele recusa
coordenadas fora de 0 a 1, NaN, tipos desconhecidos, nomes de tecla compridos e texto
acima do limite.

## Relay (`server/`)

Um módulo novo, `server/src/ws/remoteControl.ts`, com a máquina de estados por live
(slot). Ele é testável sem sockets, no estilo de `audience.ts` e `audioVariants.ts`.

Estado por live: `none` → `pending(requester)` → `active(controller)` → `none`.

- `request-remote-control`: aceito só se a live anunciou `remoteControl`, se quem pede
  está assistindo aquele slot, não é o presenter e tem identidade **verificada** (login
  da Janja assinado, `isVerified`). Um `userId` que o cliente só declarou não basta, senão
  qualquer um pediria em nome de um amigo. Conexões `spectatorOnly` e admins ocultos
  (`hidden`) também não podem pedir (decisão minha). Nesses casos a resposta é
  `ended/unavailable`. Se já há um
  pedido pendente ou um controle ativo de outra pessoa, quem pede recebe `ended/busy`. Se
  aceito, o presenter recebe `remote-control-requested` e quem pede recebe `pending`.
- O pedido expira em 30 s sem resposta (`ended/expired` para os dois).
- `answer-remote-control`: só vale vindo do socket presenter daquele slot e para o
  `userId` pendente. Com `allow`, os dois recebem `active`. Sem `allow`, recebem
  `ended/denied`.
- `remote-input`: repassado ao socket presenter só se o estado é `active` e quem mandou é
  a conexão do controlador. Fora disso é descartado em silêncio. O relay também limita a
  taxa: no máximo 240 eventos por segundo por conexão, e o excesso é descartado. O evento
  passa por `isRemoteInputEvent` antes do repasse.
- Termina (`ended`, com motivo, para os dois lados) quando: o presenter manda `release`;
  o controlador manda `release`; a live para; o socket do controlador fecha ou troca de
  slot (`select-stream`); o socket presenter fecha.
- A permissão vale para a conexão que pediu, não para o usuário: outra aba ou outro PC do
  mesmo usuário não herda o controle.

## App de desktop (`desktop-rs/`)

### Lado de quem assiste (player)

- `player`: guarda `StreamInfo.remote_control` e o estado do controle (`Idle`,
  `Pending`, `Active`), alimentado por `remote-control-state`.
- `ui/player_menus.rs`: o botão "Pedir controle" na barra do player, só quando a live
  aceita e não é a sua. Ele vira "Aguardando…" durante o pedido (clicar cancela) e
  "Soltar controle" com o controle ativo. Quando o pedido é recusado, expira ou o
  controle acaba, aparece um aviso curto no estilo atual ("Fulano recusou o pedido",
  "O controle acabou").
- Captura (`ui/stage.rs`, sobre o retângulo do vídeo): com o controle ativo, os eventos
  de ponteiro sobre a imagem viram `move`, `button` e `wheel` normalizados pelo retângulo
  da imagem, descontadas as tarjas do letterbox. O teclado só é capturado enquanto o
  vídeo tem foco (o viewer clicou nele). Clicar fora do vídeo tira o foco, e a dica
  "Clique no vídeo para controlar · clique fora para soltar o teclado" fica visível. Esc
  é sempre repassado como tecla normal: jogos e diálogos precisam dele (decisão minha).
  O mouse nunca fica preso ao vídeo, então clicar fora sempre funciona. Os
  movimentos de mouse vão no máximo a 60 por segundo (o último ganha). Cliques, teclas e
  texto vão na hora.
- PiP: o controle continua valendo, mas a captura de input só acontece na janela
  principal. No PiP só se vê.

### Lado de quem transmite

- `relay/presenter.rs`: `interpret` ganha `RemoteControlRequested { user_id, name }`,
  `RemoteControlState { … }` e `RemoteInput(RemoteInputEvent)`. A Janja desktop manda
  `remoteControl: true` no `start-presenting`.
- `broadcast/live.rs`: repassa os eventos novos pelo `notify` (`LiveStatus`) para a UI e
  entrega `RemoteInput` a um injetor.
- Módulo novo `broadcast/remote_input.rs` (ou `remote/`), com uma thread própria:
  - Só injeta se o estado local é `Active` para aquele `user_id`. Essa checagem é
    independente da do relay. Qualquer outro evento é descartado.
  - Limita a taxa localmente (o mesmo teto do relay).
  - Mapeia (x, y) normalizados para coordenadas de tela. Numa live de monitor, usa o
    retângulo do monitor (`GetMonitorInfoW`). Numa live de janela, usa os limites da
    janela (`DWMWA_EXTENDED_FRAME_BOUNDS`), recalculados a cada evento porque a janela
    pode se mover. Clique ou movimento fora da área, ou com a janela minimizada, é
    descartado. Numa live de janela, o primeiro clique traz a janela para a frente.
  - Live de janela, a regra do "nunca cai fora" (decisão minha): um clique só é injetado
    se a janela raiz sob o ponto (`WindowFromPoint` → `GetAncestor(GA_ROOT)`) é a janela
    transmitida ou uma janela do mesmo processo (menus e popups dela). Teclas e texto só
    são injetados se a janela em primeiro plano é a transmitida ou do mesmo processo. Se
    quem transmite abre outra janela por cima ou troca o foco, o input do controlador é
    descartado até a janela voltar à frente. A Janja não rouba o foco de volta sozinha.
    Numa live de monitor, a única regra é o ponto estar dentro daquele monitor.
  - Usa `SendInput` com `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` para o mouse,
    VK de uma tabela fechada (nome do egui → VK; nome fora da tabela é descartado) para
    `key`, e `KEYEVENTF_UNICODE` para `text`.
  - Guarda quais teclas e botões estão pressionados e solta todos quando o controle
    acaba por qualquer motivo, inclusive quando a live termina.
- Atalho de emergência: um hook de teclado de baixo nível (`WH_KEYBOARD_LL`) instalado
  só enquanto o controle está ativo. Ele reconhece Ctrl+Alt+Esc físico. Eventos com a
  flag `LLKHF_INJECTED` são ignorados, então quem controla não consegue disparar nem
  bloquear o atalho. Ao disparar: para a injeção, solta as teclas e manda
  `release-remote-control`.
- UI:
  - Aviso de pedido: um viewport próprio, sempre no topo e **sem roubar o foco**, no
    estilo do PiP (`ui/pip.rs`), com "Fulano quer controlar seu PC", uma linha curta de
    alerta e Permitir/Recusar. Para ninguém permitir sem querer enquanto digita ou joga
    (decisão minha): só se aceita com o mouse, não há botão padrão, Enter e Espaço não
    fazem nada, e o Permitir só fica clicável 1 s depois de o aviso aparecer. Ele aparece mesmo com a janela principal minimizada ou na bandeja,
    toca o som de alerta que já existe e some sozinho (recusando) em 30 s.
  - Barra de controle ativo: outro viewport pequeno, sempre no topo, sem borda,
    centralizado no alto do monitor transmitido. Ele mostra "Fulano está controlando seu
    PC · Ctrl+Alt+Esc corta" e o botão "Tomar de volta". Ele não pode ser fechado nem
    escondido enquanto o controle durar, e quem controla não consegue clicar nele (os
    cliques injetados sobre a barra são descartados).
  - Textos em pt-BR, cores e fontes de `ui/theme.rs`.

## Testes

- `shared`: `isRemoteInputEvent` aceita os formatos válidos e recusa coordenadas fora de
  0 a 1, NaN, tipos desconhecidos e texto ou nome de tecla grande demais.
- `server` (vitest, `remoteControl.test.ts` mais o caminho em `relay.ts`): pedido →
  permitir → input repassado; input sem permissão, de um terceiro ou de outra conexão do
  mesmo usuário é descartado; recusa; ocupado; expiração; fim ao fechar o socket do
  controlador ou do presenter, ao trocar de slot e ao parar a live; `answer` de quem não
  é o presenter é ignorado; live sem `remoteControl` recusa com `unavailable`; limite de
  taxa.
- `desktop-rs` (`cargo test --release`): `interpret` das mensagens novas; a máquina de
  estados local (só injeta em `Active`, solta tudo ao acabar); o mapeamento de
  coordenadas para monitor e janela, como funções puras sobre retângulos; a tabela de
  teclas; a normalização do lado do viewer (letterbox).
- O `SendInput` real e o hook não entram em teste automatizado. A verificação manual usa
  duas instâncias (`USERNAME=janjatest`), com a aprovação do usuário antes de iniciar uma
  live.

## Fica para quem implementar

- Nomes exatos de tipos e módulos no Rust, e onde o estado mora dentro do `Player`.
- O layout fino do aviso e da barra, dentro do visual atual.
- Como converter os deltas de rolagem do egui para `WHEEL_DELTA`.

## Release

A entrada nas Novidades (`desktop-rs/src/ui/whats_new.rs`) entra junto com a próxima
release, explicando o recurso e as limitações. O relay precisa ser atualizado na máquina
dele (`git pull` + `start-bot.bat`) antes ou junto com a release. Uma Janja nova falando
com um relay antigo não vê `remoteControl` no `StreamInfo` e simplesmente não mostra o
botão.
