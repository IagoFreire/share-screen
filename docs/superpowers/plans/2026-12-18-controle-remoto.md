# Controle remoto — plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** quem transmite pela Janja desktop pode dar a um viewer da Janja desktop o
controle de mouse e teclado da área transmitida, com permissão explícita e corte imediato.

**Architecture:** o viewer manda `remote-input` JSON pelo canal de controle. O relay guarda
o estado por live (`none → pending → active`) e só repassa o input de quem tem o controle
ativo. O app de quem transmite confere de novo o estado e injeta com `SendInput`, limitado
à área capturada.

**Tech Stack:** TypeScript (shared, server, vitest), Rust (desktop-rs: eframe/egui 0.38,
crate `windows`, toolchain `stable-x86_64-pc-windows-gnu`).

**Spec:** `docs/superpowers/specs/2026-12-18-controle-remoto-design.md` (leia antes de
cada tarefa).

## Global Constraints

- Textos visíveis em pt-BR. Cores e fontes de `desktop-rs/src/ui/theme.rs`. Não mude o
  visual existente.
- Commits locais em pt-BR, no formato `feat: …` / `test: …`, terminando com
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Nada de push nem de release.
- Não feche a Janja instalada (`C:\Users\Iago\AppData\Local\Programs\Janja-rs\janja.exe`).
  Para testar, use `USERNAME=janjatest ./target/release/janja.exe`. Não inicie live sem
  perguntar ao usuário.
- Não rode `cargo fmt` em `desktop/native/audio-helper`.
- Cargo: `/c/Users/Iago/.cargo/bin/cargo`. A entrada das Novidades não entra neste
  trabalho.
- Valores fixos: pedido expira em **30 s**; teto de **240** eventos/s por conexão (relay e
  app); mouse do viewer a no máximo **60** movimentos/s; `text` até **32** caracteres;
  Permitir clicável só **1 s** depois do aviso aparecer; atalho **Ctrl+Alt+Esc**.

## Review Focus

1. **Tecla ou botão preso** quando o controle acaba no meio de um arrastar ou de um Ctrl
   pressionado. Tudo precisa ser solto (teste na Tarefa 5).
2. **Pedido de quem não está verificado ou não assiste aquele slot**: deve ser recusado
   com `unavailable` (Tarefa 2).
3. **Segunda conexão do mesmo usuário mandando `remote-input`**: o relay descarta (Tarefa
   2).
4. **Janela transmitida movida, minimizada ou coberta**: clique fora dela é descartado
   (Tarefa 5; a parte Win32 é verificada à mão).
5. **Live que termina com o pedido ainda pendente**: o aviso some e o viewer recebe
   `ended` (Tarefas 3 e 7).

---

### Task 1: Protocolo em `shared`

**Files:**
- Modify: `shared/src/protocol.ts` (união `ControlMessage`, `StreamInfo`)
- Test: `shared/src/protocol.test.ts`

**Interfaces — Produces:**
- `type RemoteInputEvent = {t:"move",x,y} | {t:"button",button:"left"|"right"|"middle",down,x,y} | {t:"wheel",dx,dy} | {t:"key",key:string,down:boolean} | {t:"text",text:string} | {t:"modifiers",ctrl,shift,alt}`
- `type RemoteControlEndReason = "denied"|"busy"|"released"|"left"|"expired"|"unavailable"`
- `export function isRemoteInputEvent(value: unknown): value is RemoteInputEvent`
- `export const MAX_REMOTE_TEXT = 32, MAX_REMOTE_KEY_NAME = 24, MAX_REMOTE_WHEEL = 20, REMOTE_INPUT_PER_SECOND = 240, REMOTE_REQUEST_TIMEOUT_MS = 30_000`
- As mensagens da tabela do spec: `start-presenting.remoteControl?`,
  `StreamInfo.remoteControl?`, `request-remote-control {slot}`,
  `remote-control-requested {userId,name}`, `answer-remote-control {userId,allow}`,
  `release-remote-control`, `remote-control-state {slot,state,userId?,name?,reason?}`,
  `remote-input {event}`.

- [ ] **Step 1:** teste `isRemoteInputEvent`: aceita um exemplo válido de cada `t`; recusa
  `x: 1.01`, `y: -0.1`, `x: NaN`, `t: "teleport"`, `key` com 25 caracteres, `text` com 33
  caracteres, `dx: 21`, `button: "x1"`, `null`, `"move"`.
- [ ] **Step 2:** `cd shared && npx vitest run src/protocol.test.ts` → FAIL.
- [ ] **Step 3:** implemente os tipos, as constantes e o validador.
- [ ] **Step 4:** o mesmo comando → PASS. Depois rode `npx tsc --noEmit` em `shared`,
  `server` e `client` → sem erros.
- [ ] **Step 5:** commit `feat: protocolo do controle remoto`.

### Task 2: Máquina de estados no relay

**Files:**
- Create: `server/src/ws/remoteControl.ts`
- Test: `server/src/ws/remoteControl.test.ts`

**Interfaces — Produces (genérico na conexão `C`, sem sockets):**
```ts
export interface Requester<C> { conn: C; userId: string; verified: boolean;
  watchingSlot: number | null; spectatorOnly: boolean; hidden: boolean; isPresenterOfSlot: boolean }
export interface RemoteControlChange<C> { slot: number; to: C; state: "pending"|"active"|"ended";
  userId: string; reason?: RemoteControlEndReason; toPresenter: boolean }
export function createRemoteControl<C>(opts: { now: () => number; timeoutMs?: number }): {
  setAvailable(slot: number, available: boolean): void;      // remoteControl do start-presenting
  request(slot: number, r: Requester<C>, presenter: C): RemoteControlChange<C>[];
  answer(slot: number, userId: string, allow: boolean): RemoteControlChange<C>[];
  releaseByPresenter(slot: number): RemoteControlChange<C>[];
  releaseByConn(conn: C): RemoteControlChange<C>[];          // "Soltar controle" / cancelar pedido
  connGone(conn: C): RemoteControlChange<C>[];               // close ou select-stream para outro slot, reason "left"
  slotGone(slot: number): RemoteControlChange<C>[];          // live parou ou presenter caiu
  expire(): RemoteControlChange<C>[];                        // reason "expired"
  canForward(slot: number, from: C): boolean;
  hasPending(): boolean;
}
export function createRateLimiter(perSecond: number, now: () => number): { allow(): boolean };
```
Cada mudança gera uma `RemoteControlChange` para o presenter (`toPresenter: true`) e uma
para quem pediu. Um `busy` ou `unavailable` gera só a de quem pediu.

- [ ] **Step 1:** testes (relógio falso):
  - `pedido → permitir → canForward` é true só para a conexão que pediu, e false para
    outra conexão do mesmo `userId`;
  - recusa → `ended/denied` para os dois;
  - segundo pedido com um ativo ou pendente → `busy` só para quem pediu;
  - não verificado, `spectatorOnly`, `hidden`, assistindo outro slot, presenter pedindo
    a própria live, ou `setAvailable(false)` → `unavailable`;
  - 30 001 ms sem resposta → `expire()` dá `expired`, e a 29 999 ms ainda não;
  - `answer` com outro `userId` é ignorado (`[]`);
  - `connGone` do controlador → `ended/left`; `slotGone` → `ended`; `releaseByPresenter`
    → `released`;
  - depois de `ended`, um novo pedido funciona;
  - `createRateLimiter(240)`: 240 `allow()` no mesmo segundo dão true, o 241º dá false,
    e depois de 1 s volta a dar true.
- [ ] **Step 2:** `cd server && npx vitest run src/ws/remoteControl.test.ts` → FAIL.
- [ ] **Step 3:** implemente.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** commit `feat: estado do controle remoto no relay`.

### Task 3: Ligar no `relay.ts`

**Files:**
- Modify: `server/src/ws/relay.ts` (`ConnectionState`, `handleControlMessage`,
  `start-presenting`, `select-stream`, `handleSlotWentAway`, `handleClose`)
- Test: `server/src/ws/remoteControlRelay.test.ts`, usando o mesmo tipo de harness dos
  testes existentes em `server/src/ws/*.test.ts`. Se não houver harness de socket,
  extraia o despacho para funções testáveis.

**Interfaces — Consumes:** Task 1 e Task 2. Uma instância de `createRemoteControl` por
`Room`, e um rate limiter por `ConnectionState` (campo `remoteInputLimiter`).

Regras: `start-presenting.remoteControl === true` liga `StreamInfo.remoteControl` e
`setAvailable`. `remote-control-requested.name` vem de `resolveUserName`. `remote-input`
passa por `isRemoteInputEvent`, `canForward` e o limiter, e vai ao socket presenter do
slot. Qualquer falha descarta em silêncio. O `expire()` roda num `setInterval` de 1 s,
ligado só enquanto `hasPending()` é true em alguma sala.

- [ ] **Step 1:** testes do caminho completo:
  - a live com `remoteControl` aparece em `streams-changed`;
  - viewer verificado pede → o presenter recebe `remote-control-requested` com nome;
  - `answer allow` → os dois recebem `active`;
  - `remote-input` do controlador chega ao presenter e o de um terceiro não;
  - evento inválido (`x: 2`) não chega;
  - o viewer fecha o socket → o presenter recebe `ended/left`;
  - `stop-presenting` → o viewer recebe `ended`.
- [ ] **Step 2:** `npx vitest run src/ws/remoteControlRelay.test.ts` → FAIL.
- [ ] **Step 3:** implemente.
- [ ] **Step 4:** `npx vitest run` e `npx tsc --noEmit` em `server` → tudo passa.
- [ ] **Step 5:** commit `feat: relay repassa o controle remoto só com permissão`.

### Task 4: Mensagens no app Rust

**Files:**
- Modify: `desktop-rs/src/relay/presenter.rs` (`PresenterEvent`, `interpret`, o
  `start-presenting` com `remoteControl: true`)
- Create: `desktop-rs/src/remote/mod.rs`, `desktop-rs/src/remote/event.rs` (registre em
  `main.rs`)
- Modify: `desktop-rs/src/player/` (onde o `StreamInfo` é lido e as mensagens do viewer
  são interpretadas)

**Interfaces — Produces:**
```rust
pub enum RemoteInputEvent { Move{x:f32,y:f32}, Button{button:MouseButton,down:bool,x:f32,y:f32},
  Wheel{dx:f32,dy:f32}, Key{key:String,down:bool}, Text(String), Modifiers{ctrl:bool,shift:bool,alt:bool} }
pub enum MouseButton { Left, Right, Middle }
impl RemoteInputEvent { pub fn from_json(v:&Value)->Option<Self>; pub fn to_json(&self)->Value }
pub enum ControlState { Pending, Active, Ended(String /*reason*/) }
// PresenterEvent ganha:
RemoteControlRequested{ user_id:String, name:Option<String> },
RemoteControlState{ state:ControlState, user_id:String, name:Option<String> },
RemoteInput(RemoteInputEvent),
```
O lado do viewer ganha `stream.remote_control: bool` e um evento `RemoteControlState`
para o próprio pedido, com o mesmo `ControlState`. `from_json` aplica as mesmas regras de
`isRemoteInputEvent`.

- [ ] **Step 1:** testes:
  - `interpret` das três mensagens novas;
  - `from_json`/`to_json` dão ida e volta para cada variante;
  - `from_json` recusa `x: 1.5`, `text` com 33 caracteres e `t: "teleport"`;
  - o `start-presenting` montado contém `"remoteControl": true`;
  - o player lê `remoteControl` do `StreamInfo`, com `false` quando ele não vem.
- [ ] **Step 2:** `cargo test --release remote` → FAIL.
- [ ] **Step 3:** implemente.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** commit `feat: Janja entende as mensagens do controle remoto`.

### Task 5: Injetor (lógica pura + `SendInput`)

**Files:**
- Create: `desktop-rs/src/remote/area.rs` (mapeamento), `desktop-rs/src/remote/keys.rs`
  (tabela egui → VK), `desktop-rs/src/remote/injector.rs` (estado, teclas presas, thread)

**Interfaces — Produces:**
```rust
pub struct ScreenRect { pub left:i32, pub top:i32, pub right:i32, pub bottom:i32 }
pub fn to_screen(rect:ScreenRect, x:f32, y:f32) -> Option<(i32,i32)>;  // None fora de 0..=1
pub fn vk_for(name:&str) -> Option<u16>;                                // tabela fechada
pub enum Area { Monitor(isize), Window(isize) }                         // de capture::Target
pub struct Injector { /* thread */ }
impl Injector {
  pub fn start(area: Area) -> Self;
  pub fn activate(&self, user_id: String);
  pub fn deactivate(&self);                          // solta tudo
  pub fn set_blocked(&self, rect: Option<ScreenRect>); // retângulo da barra (Task 7)
  pub fn push(&self, user_id: &str, event: RemoteInputEvent);
}
// Núcleo testável, sem Win32:
pub struct Gate { /* user_id ativo, teclas/botões pressionados, limiter, blocked */ }
impl Gate { pub fn accept(&mut self, user_id:&str, ev:&RemoteInputEvent, point:Option<(i32,i32)>, now:Instant) -> bool;
            pub fn release_all(&mut self) -> Vec<Release>; }
pub enum Release { Key(u16), Button(MouseButton) }
```
A regra de janela do spec (`WindowFromPoint` → `GA_ROOT`, mesmo processo, primeiro plano
para teclas) fica em `fn window_allows(target:isize, point:Option<(i32,i32)>,
keyboard:bool) -> bool`, verificada à mão. O mouse usa `MOUSEEVENTF_ABSOLUTE |
MOUSEEVENTF_VIRTUALDESK`, normalizando para 0..65535 sobre `SM_*VIRTUALSCREEN`. O texto
usa `KEYEVENTF_UNICODE`. A rolagem vai como `WHEEL_DELTA * linhas`. O processo precisa
estar com DPI awareness por monitor (confira o manifest ou o início do app).

- [ ] **Step 1:** testes:
  - `to_screen` num monitor em (−1920, 0, 0, 1080) leva (0.5, 0.5) a (−960, 540) e
    recusa 1.01;
  - `vk_for("Enter") == Some(VK_RETURN)`, `vk_for("A")` existe, `vk_for("LWin") == None`;
  - `Gate` recusa evento sem `activate` e de outro `user_id`;
  - com `Button{Left,down:true}` e `Key{"A",down:true}` aceitos, `release_all` devolve os
    dois, e chamado de novo devolve vazio;
  - clique com `point` dentro de `blocked` é recusado;
  - o 241º evento no mesmo segundo é recusado.
- [ ] **Step 2:** `cargo test --release remote::` → FAIL.
- [ ] **Step 3:** implemente.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** commit `feat: injetor de input do controle remoto`.

### Task 6: Atalho de emergência e ligação na live

**Files:**
- Create: `desktop-rs/src/remote/panic_key.rs` (`WH_KEYBOARD_LL`)
- Modify: `desktop-rs/src/broadcast/live.rs` (`LiveStatus` ganha
  `RemoteRequested{user_id,name}` e `RemoteState{state,user_id,name}`; `RemoteInput` vai
  ao `Injector`; o fim da live chama `deactivate`)

**Interfaces — Produces:** `pub fn install(on_panic: impl Fn() + Send + 'static) ->
PanicKey` (o `Drop` remove o hook; o hook precisa de uma thread com message loop).
`pub fn is_panic(vk:u16, ctrl:bool, alt:bool, injected:bool) -> bool`. A live ganha
`Live::answer_remote(user_id:&str, allow:bool)` e `Live::release_remote()`, que mandam
`answer-remote-control` e `release-remote-control`. O hook é instalado em
`RemoteState Active` e removido em `Ended`.

- [ ] **Step 1:** teste: `is_panic` é true só para `(VK_ESCAPE, true, true, false)`.
- [ ] **Step 2:** `cargo test --release panic` → FAIL.
- [ ] **Step 3:** implemente o hook e a ligação na live.
- [ ] **Step 4:** `cargo test --release` → PASS.
- [ ] **Step 5:** commit `feat: Ctrl+Alt+Esc corta o controle remoto`.

### Task 7: UI de quem transmite (aviso e barra)

**Files:**
- Create: `desktop-rs/src/ui/remote_prompt.rs`, `desktop-rs/src/ui/remote_bar.rs`
- Modify: onde `LiveStatus` chega na UI (siga `LiveStatus::Alert` em `ui/`)

Os dois são viewports próprios, no padrão de `ui/pip.rs` (deferred, sempre no topo, sem
borda).
- **Aviso:** "{nome} quer controlar seu PC", com a linha "Essa pessoa vai poder usar seu
  mouse e teclado na área transmitida." e os botões Recusar e Permitir. Ele não pega
  foco (`with_active(false)` ou equivalente) e não tem botão padrão. O Permitir fica
  desabilitado por 1 s. Ele some com `ended` vindo do relay (expirou, a live acabou,
  quem pediu cancelou). Toca o som de alerta que já existe. Sem nome, usa "Alguém".
- **Barra:** "{nome} está controlando seu PC · Ctrl+Alt+Esc corta" e o botão "Tomar de
  volta", centralizada no topo do monitor transmitido (numa live de janela, no monitor
  da janela). Não tem como fechar. O retângulo dela vai para `Injector::set_blocked`.

- [ ] **Step 1:** teste puro: `fn allow_enabled(shown_at:Instant, now:Instant) -> bool` é
  false em 999 ms e true em 1000 ms.
- [ ] **Step 2:** `cargo test --release allow_enabled` → FAIL.
- [ ] **Step 3:** implemente.
- [ ] **Step 4:** `cargo build --release` e `cargo test --release` → PASS.
- [ ] **Step 5:** commit `feat: aviso e barra do controle remoto`.

### Task 8: Player de quem assiste

**Files:**
- Modify: `desktop-rs/src/ui/player_menus.rs` (botão), `desktop-rs/src/ui/stage.rs`
  (captura sobre o vídeo), `desktop-rs/src/player/mod.rs` (estado e envio)
- Create: `desktop-rs/src/remote/capture.rs` (tradução pura egui → `RemoteInputEvent`)

**Interfaces — Produces:**
```rust
pub fn normalize(image: egui::Rect, pos: egui::Pos2) -> Option<(f32,f32)>; // None fora da imagem (letterbox)
pub fn translate(ev: &egui::Event, image: egui::Rect, keyboard_focus: bool) -> Vec<RemoteInputEvent>;
pub struct MoveThrottle { /* 60/s, guarda o último */ }
impl MoveThrottle { pub fn offer(&mut self, ev: RemoteInputEvent, now: Instant) -> Option<RemoteInputEvent>;
                    pub fn flush(&mut self, now: Instant) -> Option<RemoteInputEvent>; }
```
`Player::request_remote()`, `Player::release_remote()` e `Player::send_remote(ev)`.

Textos: o botão "Pedir controle", "Aguardando…" (clicar cancela) e "Soltar controle". Ele
só aparece se `stream.remote_control` e a live não for a sua. A dica sobre o vídeo diz
"Clique no vídeo para controlar · clique fora para soltar o teclado". Os avisos, curtos:
"{nome} recusou o pedido", "{nome} não respondeu", "Já tem alguém controlando",
"Controle remoto indisponível nesta live", "O controle acabou". `Key` só vai para teclas
que não produzem texto (ou com Ctrl/Alt); o resto vai em `Text`. Esc é repassado. O PiP
não captura.

- [ ] **Step 1:** testes:
  - `normalize` com imagem (100, 50)–(300, 150) leva (200, 100) a (0.5, 0.5) e devolve
    `None` em (50, 100);
  - `translate` de `Event::Text("ç")` com foco dá `Text("ç")` e sem foco dá vazio;
  - `Key A` sem modificador não gera `Key` (vai como texto), e com Ctrl gera
    `Key{"A"}`;
  - `MoveThrottle` deixa passar um movimento a cada 16,6 ms e o `flush` entrega o
    último.
- [ ] **Step 2:** `cargo test --release capture` → FAIL.
- [ ] **Step 3:** implemente.
- [ ] **Step 4:** `cargo test --release` → PASS.
- [ ] **Step 5:** commit `feat: pedir e usar o controle remoto no player`.

### Task 9: Verificação final

- [ ] `cd desktop-rs && cargo test --release` → tudo passa.
- [ ] `cd server && npx vitest run && npx tsc --noEmit`, a mesma coisa em `client` e
  `shared` → tudo passa.
- [ ] `cargo build --release` sem warnings novos.
- [ ] Peça ao usuário para testar com duas instâncias (a instalada e `janjatest`). Não
  inicie live por conta própria.
- [ ] Revisão final do branch inteiro. Commit de ajustes, se houver.
