import fs from "node:fs";
import path from "node:path";
import {
  app,
  BrowserWindow,
  desktopCapturer,
  ipcMain,
  Notification,
  safeStorage,
  session,
  shell,
  type IpcMainEvent,
  type IpcMainInvokeEvent,
} from "electron";
import { autoUpdater } from "electron-updater";
import type { DesktopLoginResponse, StoredLogin } from "@screenshare-bot/shared";
import { LOGIN_TIMEOUT_MS, runLoopbackLogin } from "./auth/loopbackLogin";
import { createSessionStore } from "./auth/sessionStore";
import { createLolBridge } from "./lol/bridge";
import { APP_NAME, userDataPath } from "./appIdentity";
import { APP_ICON_PATH, createAppTray, type AppTray } from "./appTray";
import { decideCloseAction, isNotification } from "./tray";
import { toIpcResult } from "./ipcResult";
import { isExeName, listAudioApps, startAppAudio, type AppAudioCapture } from "./audioHelper";
import { buildContentSecurityPolicy, isAllowedPermission } from "./webSecurity";
import { createSourceSelection, isSourceId, pickDisplayMedia, THUMBNAIL_SIZE, toDesktopSource } from "./capture";
import { isAllowedNavigation } from "./navigation";
import { pickServerOrigin, serverOriginCandidates } from "./serverOrigin";
import { createUpdateTracker } from "./updates";
import { DEEP_LINK_SCHEME, findTransmitLink, type TransmitLink } from "./deepLink";
import { mainWindowWebPreferences } from "./windowOptions";
import { MAX_SYSTEM_SOUND_BYTES, systemSoundPath } from "./systemSounds";

/**
 * Electron main process. The window is a thin shell around desktop.html, which the
 * relay serves like any other client page; this process only does what a web page
 * can't: frameless window chrome, capture-source picking, the OAuth loopback, the tray.
 */

const serverCandidates = serverOriginCandidates(process.env);
/** Picked at startup among serverCandidates (see pickServerOrigin); fixed for the session. */
let serverOrigin = serverCandidates[0]!;
let appUrl = `${serverOrigin}/desktop.html`;
/** How long a candidate server gets to answer before it counts as down. */
const SERVER_PROBE_TIMEOUT_MS = 4000;

async function isServerUp(origin: string): Promise<boolean> {
  const response = await fetch(`${origin}/api/config`, { signal: AbortSignal.timeout(SERVER_PROBE_TIMEOUT_MS) });
  return response.ok;
}

/**
 * The page failed to load: if the bot now answers at another candidate (it moved between
 * the tunnel and the home port), start over there. Everything here -- CSP, permissions,
 * navigation -- is bound to the origin picked at startup, so a restart is the clean switch.
 */
async function followMovedServer(): Promise<void> {
  for (const origin of serverCandidates.filter((candidate) => candidate !== serverOrigin)) {
    if (await isServerUp(origin).catch(() => false)) {
      app.relaunch();
      app.exit(0);
      return;
    }
  }
}

/** Chromium's "navigation aborted" -- a redirect or a newer load, not a real failure. */
const ERR_ABORTED = -3;

/** Time the page gets to send stop-presenting before a quit tears the window down. */
const QUIT_GRACE_MS = 400;
const APP_USER_MODEL_ID = "dev.iagofreire.screenshare";
/** Upper bound on the exclusion list a page may send to the audio helper. */
const MAX_EXCLUDED_APPS = 50;

let mainWindow: BrowserWindow | null = null;
let appTray: AppTray | null = null;
/** Mirrors the page's broadcast state (desktop:set-live). */
let isLive = false;
let isQuitting = false;

/** Picked in desktop.html's own picker; granted on the page's next getDisplayMedia(). */
const sourceSelection = createSourceSelection();

/** Followed for the title bar's update button (see updates.ts). */
const updates = createUpdateTracker((status) => mainWindow?.webContents.send("desktop:update-status", status));

/** Only the server's own pages may drive the IPC bridge (see navigation.ts). */
function isTrustedSender(event: IpcMainEvent | IpcMainInvokeEvent): boolean {
  return isAllowedNavigation(event.senderFrame?.url ?? "", serverOrigin);
}

function assertTrustedSender(event: IpcMainInvokeEvent): void {
  if (!isTrustedSender(event)) throw new Error("Origem não autorizada.");
}

/**
 * Answers the page's getDisplayMedia() with the source it picked beforehand (see
 * capture.ts). Anything else -- no pick, or a window that closed in between -- is denied.
 */
function installDisplayMediaHandler(): void {
  session.defaultSession.setDisplayMediaRequestHandler((request, callback) => {
    const pick = sourceSelection.take();
    if (!isAllowedNavigation(request.frame?.url ?? "", serverOrigin)) {
      callback({});
      return;
    }
    desktopCapturer
      .getSources({ types: ["screen", "window"] })
      .then((sources) => callback(pickDisplayMedia(pick, sources) ?? {}))
      .catch((error: unknown) => {
        console.error("Listing capture sources failed:", error);
        callback({});
      });
  });
}

/** CSP on the server's pages and a permission allowlist -- see webSecurity.ts. */
function installWebSecurity(): void {
  const policy = buildContentSecurityPolicy(serverOrigin);
  session.defaultSession.webRequest.onHeadersReceived({ urls: [`${serverOrigin}/*`] }, (details, callback) => {
    if (details.resourceType !== "mainFrame") {
      callback({});
      return;
    }
    callback({ responseHeaders: { ...details.responseHeaders, "Content-Security-Policy": [policy] } });
  });
  session.defaultSession.setPermissionRequestHandler((_contents, permission, callback, details) => {
    const mediaTypes = "mediaTypes" in details ? details.mediaTypes : undefined;
    callback(isAllowedPermission(permission, details.requestingUrl, serverOrigin, mediaTypes));
  });
  // The microphone's check carries its media type; without it the page's device list
  // (voice rooms) would come back unnamed.
  session.defaultSession.setPermissionCheckHandler((_contents, permission, requestingOrigin, details) => {
    const mediaType = "mediaType" in details ? details.mediaType : undefined;
    return isAllowedPermission(permission, requestingOrigin, serverOrigin, mediaType ? [mediaType] : undefined);
  });
}

function showOfflinePage(window: BrowserWindow): void {
  void window.loadFile(path.join(__dirname, "../../static/offline.html"), { query: { target: appUrl } });
}

function createMainWindow(): BrowserWindow {
  const window = new BrowserWindow({
    width: 1280,
    height: 800,
    minWidth: 940,
    minHeight: 560,
    frame: false,
    backgroundColor: "#313338",
    title: APP_NAME,
    icon: APP_ICON_PATH,
    show: false,
    webPreferences: mainWindowWebPreferences(path.join(__dirname, "../preload/index.js")),
  });

  window.once("ready-to-show", () => window.show());

  // Mid-broadcast, the close button tucks the window into the tray instead of ending
  // the live; "Sair" in the tray (or quitting Windows) still closes for real.
  window.on("close", (event) => {
    if (decideCloseAction({ live: isLive, quitting: isQuitting }) === "hide-to-tray") {
      event.preventDefault();
      window.hide();
    }
  });

  window.webContents.on("will-navigate", (event, url) => {
    if (isAllowedNavigation(url, serverOrigin)) return;
    event.preventDefault();
    if (/^https?:/.test(url)) void shell.openExternal(url);
  });

  window.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:/.test(url)) void shell.openExternal(url);
    return { action: "deny" };
  });

  // A reload (logout, an invalid session) or a renderer crash takes the page's broadcast
  // with it, and nothing on the page is left to send setLive(false). Without this the
  // tray would keep the live badge and the close button would keep hiding the window.
  window.webContents.on("did-start-navigation", (details) => {
    if (!details.isMainFrame || details.isSameDocument) return;
    setLiveState(false);
    stopAppAudio();
  });
  window.webContents.on("render-process-gone", () => {
    setLiveState(false);
    stopAppAudio();
  });

  // Server down or the tunnel offline: a local page with a retry button beats a blank window.
  window.webContents.on("did-fail-load", (_event, errorCode, _description, _url, isMainFrame) => {
    if (!isMainFrame || errorCode === ERR_ABORTED) return;
    showOfflinePage(window);
    void followMovedServer();
  });

  void window.loadURL(appUrl);
  return window;
}

/** The bundled per-app audio helper (desktop/native/audio-helper). */
function audioHelperPath(): string {
  return app.isPackaged
    ? path.join(process.resourcesPath, "audio-helper.exe")
    : path.join(__dirname, "../../native/audio-helper/target/release/audio-helper.exe");
}

let appAudio: AppAudioCapture | null = null;

function stopAppAudio(): void {
  appAudio?.stop();
  appAudio = null;
}

function setLiveState(live: boolean): void {
  isLive = live;
  appTray?.setLive(live);
}

function showMainWindow(): void {
  if (!mainWindow) return;
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

/**
 * A janja:// transmit link (deepLink.ts), kept until the page takes it: at a cold start
 * the page is still loading, or still on the login screen, when the link arrives.
 */
let pendingTransmit: TransmitLink | null = null;

/** Relaunched by a janja:// link while running: hand it to the page and come forward. */
function followTransmitLink(argv: readonly string[]): void {
  const link = findTransmitLink(argv);
  if (!link) return;
  pendingTransmit = link;
  showMainWindow();
  mainWindow?.webContents.send("desktop:open-transmit");
}

/** Quitting while live first asks the page to end the broadcast, so viewers see it stop. */
function quitApp(): void {
  endLiveThen(() => app.quit());
}

/** Restarts into the downloaded update, ending a live first like quitApp. */
function installUpdate(): void {
  // Silent: the installer is one-click anyway; then the new version opens by itself.
  endLiveThen(() => autoUpdater.quitAndInstall(true, true));
}

function endLiveThen(quit: () => void): void {
  const finish = () => {
    isQuitting = true;
    quit();
  };
  if (!isLive) {
    finish();
    return;
  }
  mainWindow?.webContents.send("desktop:end-live");
  setTimeout(finish, QUIT_GRACE_MS);
}

/** Feeds every updater event -- the startup check's too -- into the update tracker. */
function followUpdates(): void {
  autoUpdater.on("checking-for-update", () => updates.checking());
  autoUpdater.on("update-available", (info) => updates.available(info.version));
  autoUpdater.on("download-progress", (progress) => updates.progress(progress.percent));
  autoUpdater.on("update-downloaded", (info) => updates.downloaded(info.version));
  autoUpdater.on("update-not-available", () => updates.notAvailable());
  autoUpdater.on("error", (error) => {
    console.error("Updater error:", error);
    updates.failed();
  });
}

function registerIpc(): void {
  ipcMain.on("desktop:set-live", (event, live: unknown) => {
    if (!isTrustedSender(event)) return;
    setLiveState(live === true);
  });

  ipcMain.handle("desktop:update-state", (event) => {
    assertTrustedSender(event);
    return { version: app.getVersion(), status: app.isPackaged ? updates.status() : { state: "unsupported" } };
  });

  ipcMain.handle("desktop:update-check", async (event) => {
    assertTrustedSender(event);
    if (!app.isPackaged || updates.isBusy()) return;
    // A failure also arrives as the updater's "error" event, which the tracker explains.
    await autoUpdater.checkForUpdates().catch((error: unknown) => console.error("Update check failed:", error));
  });

  ipcMain.on("desktop:update-install", (event) => {
    if (isTrustedSender(event) && updates.status().state === "ready") installUpdate();
  });

  ipcMain.handle("desktop:audio-apps", async (event) => {
    assertTrustedSender(event);
    return listAudioApps(audioHelperPath(), process.pid);
  });

  // Excludes this app's whole process tree (process.pid) on top of the user's list.
  ipcMain.handle("desktop:audio-start", async (event, exclude: unknown) => {
    assertTrustedSender(event);
    return toIpcResult(
      (async () => {
        if (!Array.isArray(exclude) || exclude.length > MAX_EXCLUDED_APPS || !exclude.every(isExeName)) {
          throw new Error("Lista de apps inválida.");
        }
        if (!fs.existsSync(audioHelperPath())) throw new Error("A captura de áudio por app não está disponível.");
        stopAppAudio();
        const sender = event.sender;
        appAudio = startAppAudio(
          audioHelperPath(),
          process.pid,
          exclude,
          (block) => {
            if (!sender.isDestroyed()) sender.send("desktop:audio-block", block);
          },
          () => {
            appAudio = null;
            if (!sender.isDestroyed()) sender.send("desktop:audio-ended");
          },
          (status) => {
            if (!sender.isDestroyed()) sender.send("desktop:audio-status", status);
          },
        );
      })(),
    );
  });

  ipcMain.on("desktop:audio-stop", (event) => {
    if (isTrustedSender(event)) stopAppAudio();
  });

  // Windows' device sound for the alert button, read from this PC (systemSounds.ts).
  ipcMain.handle("desktop:alert-sound", async (event, sound: unknown) => {
    assertTrustedSender(event);
    const file = systemSoundPath(sound, process.env.SystemRoot);
    if (!file) return null;
    try {
      const stat = await fs.promises.stat(file);
      if (!stat.isFile() || stat.size > MAX_SYSTEM_SOUND_BYTES) return null;
      return new Uint8Array(await fs.promises.readFile(file));
    } catch {
      return null; // No such sound on this Windows: the page imitates it.
    }
  });

  // Apps an admin took out of the running live (set-app-audio-disabled), the whole list.
  ipcMain.on("desktop:audio-disable", (event, exes: unknown) => {
    if (!isTrustedSender(event)) return;
    if (!Array.isArray(exes) || exes.length > MAX_EXCLUDED_APPS || !exes.every(isExeName)) return;
    appAudio?.setDisabled(exes);
  });

  ipcMain.on("desktop:notify", (event, title: unknown, body: unknown) => {
    if (!isTrustedSender(event) || !isNotification(title, body) || !Notification.isSupported()) return;
    const notification = new Notification({ title: title as string, body: body as string });
    notification.on("click", showMainWindow);
    notification.show();
  });

  ipcMain.on("desktop:focus", (event) => {
    if (isTrustedSender(event)) showMainWindow();
  });

  ipcMain.handle("desktop:take-open-transmit", (event) => {
    assertTrustedSender(event);
    const link = pendingTransmit;
    pendingTransmit = null;
    return link;
  });

  ipcMain.on("desktop:window", (event, action: unknown) => {
    const window = BrowserWindow.fromWebContents(event.sender);
    if (!window || !isTrustedSender(event)) return;
    if (action === "minimize") window.minimize();
    else if (action === "toggle-maximize") window.isMaximized() ? window.unmaximize() : window.maximize();
    else if (action === "close") window.close();
  });

  ipcMain.handle("desktop:get-sources", async (event) => {
    assertTrustedSender(event);
    const sources = await desktopCapturer.getSources({
      types: ["screen", "window"],
      thumbnailSize: THUMBNAIL_SIZE,
      fetchWindowIcons: true,
    });
    return sources.map(toDesktopSource);
  });

  ipcMain.handle("desktop:select-source", async (event, id: unknown, audio: unknown) => {
    assertTrustedSender(event);
    if (!isSourceId(id)) throw new Error("Fonte de captura inválida.");
    // Anything but an explicit false keeps the default: broadcast with sound.
    sourceSelection.set({ id, audio: audio !== false });
  });

  const sessionStore = createSessionStore({
    filePath: path.join(app.getPath("userData"), "session.bin"),
    encrypt: (text) => safeStorage.encryptString(text),
    decrypt: (data) => safeStorage.decryptString(data),
  });
  // The LoL module (lol/bridge.ts) runs beside the window, with the same login.
  const lolBridge = createLolBridge({
    relayUrl: () => `${serverOrigin.replace(/^http/, "ws")}/lol`,
    loadSession: async () =>
      safeStorage.isEncryptionAvailable() ? ((await sessionStore.load())?.session ?? null) : null,
    settingsPath: path.join(app.getPath("userData"), "lol.json"),
    historyPath: path.join(app.getPath("userData"), "lol-history.json"),
  });
  lolBridge.start().catch((error: unknown) => console.error("LoL bridge failed to start:", error));
  let loginInProgress: Promise<StoredLogin> | null = null;
  let loginAbort: AbortController | null = null;

  // Resolves to an IpcResult rather than rejecting, so the page shows the pt-BR message
  // itself instead of Electron's "Error invoking remote method ..." wrapper.
  ipcMain.handle("desktop:login", async (event) => {
    assertTrustedSender(event);
    // A second click while the browser is open joins the running login instead of
    // failing on the busy loopback port.
    if (!loginInProgress) {
      loginAbort = new AbortController();
      loginInProgress = runLoopbackLogin({
        openExternal: (url) => shell.openExternal(url),
        fetchClientId: fetchDiscordClientId,
        exchange: exchangeLoginCode,
        timeoutMs: LOGIN_TIMEOUT_MS,
        signal: loginAbort.signal,
      })
        .then(async (login) => {
          if (safeStorage.isEncryptionAvailable()) await sessionStore.save(login);
          lolBridge.reconnect();
          showMainWindow();
          return login;
        })
        .finally(() => {
          loginInProgress = null;
          loginAbort = null;
        });
    }
    return toIpcResult(loginInProgress);
  });

  ipcMain.handle("desktop:login-with-code", async (event, code: unknown) => {
    assertTrustedSender(event);
    return toIpcResult(
      redeemLoginCode(code).then(async (login) => {
        if (safeStorage.isEncryptionAvailable()) await sessionStore.save(login);
        lolBridge.reconnect();
        showMainWindow();
        return login;
      }),
    );
  });

  ipcMain.handle("desktop:cancel-login", async (event) => {
    assertTrustedSender(event);
    loginAbort?.abort();
  });

  ipcMain.handle("desktop:get-stored-login", async (event) => {
    assertTrustedSender(event);
    return safeStorage.isEncryptionAvailable() ? sessionStore.load() : null;
  });

  ipcMain.handle("desktop:logout", async (event) => {
    assertTrustedSender(event);
    await sessionStore.clear();
    lolBridge.reconnect();
  });
}

async function fetchDiscordClientId(): Promise<string> {
  const response = await fetch(`${serverOrigin}/api/config`);
  const body = (await response.json()) as { clientId?: unknown };
  if (!response.ok || typeof body.clientId !== "string" || !body.clientId) {
    throw new Error(`GET /api/config failed with HTTP ${response.status}.`);
  }
  return body.clientId;
}

async function exchangeLoginCode(code: string): Promise<DesktopLoginResponse> {
  const response = await fetch(`${serverOrigin}/api/desktop/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
  });
  if (!response.ok) throw new Error(`POST /api/desktop/login failed with HTTP ${response.status}.`);
  return (await response.json()) as DesktopLoginResponse;
}

/** "Entrar com código": a code made by the Activity, the phone or another Janja. */
async function redeemLoginCode(code: unknown): Promise<StoredLogin> {
  const digits = typeof code === "string" ? code.replace(/\s/g, "") : "";
  if (!/^\d{6}$/.test(digits)) throw new Error("O código tem 6 números.");
  let response: Response;
  try {
    response = await fetch(`${serverOrigin}/api/desktop/pair-login`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code: digits }),
    });
  } catch {
    throw new Error("Sem conexão com o servidor. Tente de novo.");
  }
  if (response.status === 401) throw new Error("Código errado ou vencido. Gere outro e tente de novo.");
  if (response.status === 429) throw new Error("Muitas tentativas. Espere um minuto.");
  if (!response.ok) throw new Error("Não deu para entrar. Tente de novo.");
  const body = (await response.json()) as DesktopLoginResponse;
  return { session: body.session, user: body.user };
}

// The data folder from before the rename (see appIdentity.ts) -- set before anything
// reads it, the single-instance lock included. A dev run's --user-data-dir still wins.
if (!app.commandLine.hasSwitch("user-data-dir")) {
  app.setPath("userData", userDataPath(app.getPath("appData")));
}

// A second launch focuses the running app instead of opening another window.
if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on("second-instance", (_event, argv) => {
    showMainWindow();
    followTransmitLink(argv);
  });

  // janja:// links (deepLink.ts) launch this app. Only an installed copy claims them: a
  // dev run registering itself would steal the links from the real install.
  if (app.isPackaged) app.setAsDefaultProtocolClient(DEEP_LINK_SCHEME);
  app.on("before-quit", () => {
    isQuitting = true;
    stopAppAudio();
  });

  // Groups notifications under the app's name instead of "electron.app.Electron".
  app.setAppUserModelId(APP_USER_MODEL_ID);

  void app.whenReady().then(async () => {
    serverOrigin = await pickServerOrigin(serverCandidates, isServerUp);
    appUrl = `${serverOrigin}/desktop.html`;
    registerIpc();
    installWebSecurity();
    installDisplayMediaHandler();
    appTray = createAppTray({
      open: showMainWindow,
      endLive: () => mainWindow?.webContents.send("desktop:end-live"),
      quit: quitApp,
    });
    // Installed copies update themselves from the GitHub Releases (see package.json
    // "publish"); a dev run has no release feed to compare against.
    if (app.isPackaged) {
      followUpdates();
      autoUpdater.checkForUpdatesAndNotify().catch((error: unknown) => console.error("Update check failed:", error));
    }
    mainWindow = createMainWindow();
    // Started by a janja:// link: the page takes it once it is ready (see pendingTransmit).
    pendingTransmit = findTransmitLink(process.argv);
  });

  app.on("window-all-closed", () => app.quit());
}
