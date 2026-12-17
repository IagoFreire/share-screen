# Janja em Rust puro

Reescrita do app do PC (hoje Electron em `desktop/` + a página `client/src/desktop`
servida pelo relay) como um único executável Rust, sem página web. O Electron continua
sendo o app oficial até esta versão fazer tudo o que ele faz; só então o instalador muda.

## O que o app faz hoje (e quanto é)

| Parte | Onde está hoje | Tamanho |
|---|---|---|
| Processo principal: janela, bandeja, login, sessão, links `janja://`, atualização | `desktop/src/main` | ~1.200 linhas |
| Ponte do LoL (cliente do LoL ↔ celular) | `desktop/src/main/lol` | ~800 linhas |
| Tela do PC: lista de canais e lives, transmitir, configurações | `client/src/desktop` | ~3.250 linhas |
| Assistir live: protocolo, decodificar H.264 e Opus, tocar | `client/src/playback`, `watchView.ts` | ~2.000 linhas |
| Transmitir: captura, codificar H.264 e Opus, sessão de apresentador | `client/src/capture`, `session` | ~1.500 linhas |
| Voz: microfone, supressão de ruído, Opus, mixagem | `client/src/voice` | ~1.100 linhas |

O transporte é todo WebSocket com o protocolo de `shared/src/protocol.ts` (nada de WebRTC):
isso torna a parte de vídeo viável em Rust.

## Escolhas

- **Interface:** `eframe`/`egui` com `wgpu`. Uma só pilha para telas e para desenhar o vídeo
  (textura), e redesenho a cada estado novo, como a página faz hoje.
- **Assíncrono e rede:** `tokio`, `reqwest` (rustls), `tokio-tungstenite`.
- **Sessão guardada:** DPAPI do Windows (como o `safeStorage` do Electron), num arquivo
  próprio em `%APPDATA%\Janja-rs`. O login do Electron não é lido: na primeira vez entra-se
  de novo (o "Entrar com código" deixa isso rápido).
- **Vídeo:** captura por Windows Graphics Capture; H.264 por Media Foundation (hardware) com
  `openh264` como reserva, para codificar e decodificar. **Áudio:** WASAPI (o código do
  `audio-helper` vem para cá), Opus, `nnnoiseless` para a supressão de ruído.

## Fases

1. **Base** — janela e tema, escolha do servidor, login com Discord (porta 53134) e com
   código, sessão guardada, sair, ponte do LoL completa (estado, comandos, histórico,
   aceitar automático). *Com isso o celular já funciona com o app Rust.*
2. **Canais e lives** — a mesma interface do app atual (barra de título própria, servidores,
   canais, painel do usuário, cabeçalho e avisos), seu canal de voz do Discord (a cada 15 s e
   ao voltar para a janela), a sala do relay onde você está (ou o lobby, se for admin) e as
   lives ativas. O aviso de que alguém abriu sua live vai junto com a fase 4.
3. **Assistir** — player de live: protocolo, H.264 (decodificador do Windows), Opus, saída de
   som, telas de espera, "Carregando a live…", barra de controles (Atualizar, vídeo, volume
   até 200%, tela cheia) e "Sair da live".
   - **3b** — ferramentas do player: menu de qualidade, "Na sala", estatísticas
     (Ctrl+Shift+S) e, só para admin, assistir oculto, alerta, encerrar live, ganho e som de app.
4. **Transmitir** — o diálogo "Transmitir" igual ao de hoje (telas e janelas com miniaturas,
   qualidade, Potato, estimativa de upload, som por app com medidores), captura por Windows
   Graphics Capture, H.264 por Media Foundation (GPU, com o codificador do Windows de reserva),
   as versões mais leves (simulcast), som dos apps pelo `audio-helper` em Opus, pausa quando
   ninguém assiste, "Ao vivo · N assistindo", alertas, aviso de quem abriu, "Encerrar
   transmissão" e a pergunta ao sair do canal.
   - **4b** — medir o upload e ajustar a taxa sozinho (sondas `uplink-probe` a cada 250 ms;
     a taxa cai 20% quando a fila do upload cresce, até 30%, e volta aos poucos), som do
     computador inteiro quando o `audio-helper` não estiver lá (loopback do Windows, sem o som
     do próprio Janja), e a prévia da própria live (clicar nela na barra lateral).
5. **Voz** — a seção "Salas de voz" igual à de hoje (criar, entrar, sair, excluir e ligar ou
   desligar para todos, só admin), quem está em cada sala com o anel de quem fala, o "AO VIVO"
   das lives da sala, o menu "Volume do usuário" (até 200%), a barra "Voz conectada" com
   microfone, fone e cancelamento de ruído, e os painéis de entrada e saída (dispositivo,
   volume do microfone, sensibilidade, "Testar microfone", "Testar saída"). Opus 48 kHz a
   40 kbps, cancelamento de ruído com RNNoise (`nnnoiseless`), volta sozinho para a sala se a
   conexão cair. Sem equivalente em Rust: o cancelamento de eco e o ganho automático do Chromium.
6. **Acabamento** ✅ — bandeja (fechar com live esconde; "Abrir Janja", "Encerrar
   transmissão", "Sair"; bolinha vermelha ao vivo), uma instância só (pipe nomeado: a
   segunda cópia passa os argumentos e sai), links `janja://transmit` (esperam o login),
   notificações do Windows ("Sua transmissão parou", "Alguém bateu na porta" com a
   janela escondida; clicar traz a janela), atualização pelo GitHub (botão e painel na
   barra; baixa `Janja-rs-Setup-<versão>.exe`, confere o SHA-256 do GitHub e roda o
   instalador quieto), enquete (lembra quem passou, esquece no logout, Lula fecha),
   "Conectar celular" (código de 6 dígitos com contagem) e instalador Inno Setup
   (`installer/build.ps1` → `target/installer/`, por usuário, sem admin).
   Testado ao vivo: enquete nos dois lados, "Conectar celular", painel de atualização
   ("só no app instalado" no debug), segunda cópia com link abrindo o Transmitir na
   primeira, fechar sem live sai de vez. Falta testar ao vivo: bandeja durante uma live,
   as notificações, instalar e atualizar pelo instalador.
   Atenção: o instalador registra `janja://` para este app, tomando os links do Electron
   no mesmo PC; a contagem do código usa o relógio do PC, como no Electron.

## 1.0: a ponte do Electron ✅

- O `build.ps1` gera, junto do instalador, o `latest.yml` que o atualizador do Electron lê.
  Publicados os dois num release, o Janja em Electron baixa este instalador e o roda com
  `--updated /S --force-run`; o Inno ignora essas opções e, sem páginas, instala direto.
- Antes de instalar, o instalador fecha o Electron (só os processos da pasta dele) e roda o
  desinstalador dele em silêncio. A pasta de dados (`%APPDATA%\ScreenShare`) fica.
- Na primeira vez, `desktop::electron_import` traz o login (chave do "Local State" aberta
  com DPAPI, `session.bin` em AES-256-GCM), a resposta da enquete (do localStorage) e os
  arquivos do LoL. Um marcador impede que rode de novo.
- `ui::whats_new` mostra "Novidades da Janja 1.0" uma vez depois da atualização; numa
  instalação nova, não.
- Testado neste PC do jeito que o Electron roda: Electron removido, Janja instalado com os
  atalhos "Janja", `janja://` apontando para ele, aberto e logado, novidades mostradas.
- Não dá para o instalador se reabrir em modo silencioso: o Windows nega (o executável
  está em uso pelo próprio instalador).
