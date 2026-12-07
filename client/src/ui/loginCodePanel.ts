import { h } from "../desktop/dom.js";
import { createPairCodeView, requestPairCode } from "./pairCodeView.js";

/**
 * "Código de login" in the Activity: a 6-digit code that logs the phone app or the
 * desktop app into this same Discord account, without another Discord login there.
 * The relay checks who asks with the Activity's own Discord token.
 */
export function openLoginCodePanel(host: HTMLElement, accessToken: string): void {
  host.querySelector(".login-code-panel")?.remove();

  const view = createPairCodeView(
    () => requestPairCode("/api/activity/pair-code", { headers: { Authorization: `Bearer ${accessToken}` } }),
    "btn-share",
  );
  const close = () => {
    view.stop();
    panel.remove();
  };
  const panel = h(
    "div",
    { class: "login-code-panel", role: "dialog", "aria-label": "Código de login" },
    h(
      "div",
      { class: "login-code-head" },
      h("strong", {}, "Código de login"),
      h("button", { class: "broadcasts-close", type: "button", title: "Fechar", onClick: close }, "×"),
    ),
    h(
      "p",
      { class: "login-code-text" },
      // Not window.location here: inside Discord that's the Activity's discordsays.com proxy.
      'No app Janja do celular ou no Janja do PC, toque em "Entrar com código" e digite:',
    ),
    view.element,
  );
  host.append(panel);
  void view.load();
}
