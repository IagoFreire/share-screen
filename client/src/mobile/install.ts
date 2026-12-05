import { h } from "../desktop/dom.js";

/**
 * "Instalar": puts the app on the home screen. Android's Chrome offers its own install
 * dialog (beforeinstallprompt), which only a tap may open; iPhone's Safari has nothing a
 * page can call, so there the button says where Safari keeps "Adicionar à Tela de Início".
 * Once installed (or opened from the home screen) the button is gone.
 */

interface InstallPromptEvent extends Event {
  prompt(): Promise<void>;
  userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}

const IOS_HELP = 'No iPhone: toque em Compartilhar (o quadrado com a seta) no Safari e depois em "Adicionar à Tela de Início".';

let deferred: InstallPromptEvent | null = null;
const listeners = new Set<() => void>();
const changed = () => listeners.forEach((listener) => listener());

// Chrome fires this early, often before the page has drawn: kept until the tap.
window.addEventListener("beforeinstallprompt", (event) => {
  event.preventDefault();
  deferred = event as InstallPromptEvent;
  changed();
});
window.addEventListener("appinstalled", () => {
  deferred = null;
  changed();
});

const isInstalled = () =>
  window.matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true;
const isIos = () => /iPhone|iPad|iPod/.test(navigator.userAgent);

export function createInstallButton(onHelp: (message: string) => void): HTMLElement {
  const button = h(
    "button",
    {
      class: "m-install",
      type: "button",
      onClick: () => {
        if (!deferred) return onHelp(IOS_HELP);
        const prompt = deferred;
        deferred = null;
        void prompt.prompt().then(() => prompt.userChoice).finally(changed);
      },
    },
    "Instalar",
  );
  const render = () => {
    button.hidden = isInstalled() || (!deferred && !isIos());
  };
  listeners.add(render);
  render();
  return button;
}
