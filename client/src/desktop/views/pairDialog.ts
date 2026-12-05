import type { StoredLogin } from "@screenshare-bot/shared";
import { h } from "../dom.js";

/**
 * "Conectar celular": a 6-digit code the phone app takes instead of a Discord login, for
 * this same account. It lasts a few minutes and works once; a new one replaces it.
 */

const TICK_MS = 1000;

interface PairCode {
  code: string;
  expiresAt: number;
}

async function requestCode(login: StoredLogin): Promise<PairCode> {
  const response = await fetch("/api/desktop/pair-code", {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${login.session}` },
    body: JSON.stringify({ user: login.user }),
  });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return (await response.json()) as PairCode;
}

const spaced = (code: string) => `${code.slice(0, 3)} ${code.slice(3)}`;

function timeLeft(ms: number): string {
  const seconds = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

export function openPairDialog(login: StoredLogin): void {
  let timer: ReturnType<typeof setInterval> | undefined;
  const codeBox = h("div", { class: "desk-pair-code", "aria-live": "polite" }, "······");
  const status = h("p", { class: "desk-pair-status" }, "Gerando o código…");
  const again = h("button", { class: "desk-btn-ghost", type: "button", onClick: () => void load() }, "Gerar outro");
  again.hidden = true;

  function close(): void {
    clearInterval(timer);
    backdrop.remove();
    document.removeEventListener("keydown", onKey);
  }

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape") close();
  }

  function show(pair: PairCode): void {
    codeBox.textContent = spaced(pair.code);
    codeBox.classList.remove("is-expired");
    again.hidden = true;
    clearInterval(timer);
    const tick = () => {
      const left = pair.expiresAt - Date.now();
      if (left > 0) {
        status.textContent = `Vale por ${timeLeft(left)} e só uma vez.`;
        return;
      }
      clearInterval(timer);
      codeBox.classList.add("is-expired");
      status.textContent = "Esse código venceu.";
      again.hidden = false;
    };
    tick();
    timer = setInterval(tick, TICK_MS);
  }

  async function load(): Promise<void> {
    again.hidden = true;
    status.textContent = "Gerando o código…";
    try {
      show(await requestCode(login));
    } catch {
      status.textContent = "Não deu para gerar o código. Tente de novo.";
      again.hidden = false;
    }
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
          `No celular, abra ${window.location.host}/mobile, toque em "Entrar com código do PC" e digite:`,
        ),
      ),
      h("div", { class: "desk-pair-body" }, codeBox, status),
      h(
        "footer",
        { class: "desk-modal-foot" },
        h("span", { class: "desk-spacer" }),
        again,
        h("button", { class: "desk-btn-primary", type: "button", onClick: close }, "Fechar"),
      ),
    ),
  );
  backdrop.addEventListener("click", (event) => {
    if (event.target === backdrop) close();
  });
  document.addEventListener("keydown", onKey);
  document.body.append(backdrop);
  void load();
}
