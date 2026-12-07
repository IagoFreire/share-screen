import type { StoredLogin } from "@screenshare-bot/shared";
import { createPairCodeView, requestPairCode } from "../../ui/pairCodeView.js";
import { h } from "../dom.js";

/**
 * "Conectar celular": a 6-digit code the phone app (or another Janja on a PC) takes
 * instead of a Discord login, for this same account.
 */
export function openPairDialog(login: StoredLogin): void {
  const view = createPairCodeView(
    () =>
      requestPairCode("/api/desktop/pair-code", {
        headers: { "Content-Type": "application/json", Authorization: `Bearer ${login.session}` },
        body: JSON.stringify({ user: login.user }),
      }),
    "desk-btn-ghost",
  );

  function close(): void {
    view.stop();
    backdrop.remove();
    document.removeEventListener("keydown", onKey);
  }

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape") close();
  }

  const backdrop = h(
    "div",
    { class: "desk-backdrop" },
    h(
      "div",
      { class: "desk-modal desk-modal-small", role: "dialog", "aria-modal": "true", "aria-label": "Conectar celular" },
      h(
        "header",
        { class: "desk-modal-head" },
        h("h2", { class: "desk-modal-title" }, "Conectar celular"),
        h(
          "p",
          { class: "desk-modal-sub" },
          `No celular, abra ${window.location.host}/mobile, toque em "Entrar com código" e digite:`,
        ),
      ),
      view.element,
      h(
        "footer",
        { class: "desk-modal-foot" },
        h("span", { class: "desk-spacer" }),
        h("button", { class: "desk-btn-primary", type: "button", onClick: close }, "Fechar"),
      ),
    ),
  );
  backdrop.addEventListener("click", (event) => {
    if (event.target === backdrop) close();
  });
  document.addEventListener("keydown", onKey);
  document.body.append(backdrop);
  void view.load();
}
