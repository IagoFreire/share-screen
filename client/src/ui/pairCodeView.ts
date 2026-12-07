import { h } from "../desktop/dom.js";

/**
 * The 6-digit login code with its countdown, shared by the desktop app's "Conectar
 * celular" and the Activity's "Código de login". A code works once, for a few minutes;
 * asking again replaces it.
 */

export interface PairCode {
  code: string;
  expiresAt: number;
}

export interface PairCodeView {
  element: HTMLElement;
  /** Asks for a (new) code and starts its countdown. */
  load(): Promise<void>;
  /** Stops the countdown; call when the view goes away. */
  stop(): void;
}

const TICK_MS = 1000;

const spaced = (code: string) => `${code.slice(0, 3)} ${code.slice(3)}`;

function timeLeft(ms: number): string {
  const seconds = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** POSTs to `url` and reads the code; any failure becomes an Error. */
export async function requestPairCode(url: string, init: RequestInit): Promise<PairCode> {
  const response = await fetch(url, { method: "POST", ...init });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return (await response.json()) as PairCode;
}

export function createPairCodeView(fetchCode: () => Promise<PairCode>, buttonClass: string): PairCodeView {
  let timer: ReturnType<typeof setInterval> | undefined;
  const codeBox = h("div", { class: "pair-code", "aria-live": "polite" }, "··· ···");
  const status = h("p", { class: "pair-status" }, "Gerando o código…");
  const again = h("button", { class: buttonClass, type: "button", onClick: () => void load() }, "Gerar outro");
  again.hidden = true;

  function show(pair: PairCode): void {
    codeBox.textContent = spaced(pair.code);
    codeBox.classList.remove("is-expired");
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
      show(await fetchCode());
    } catch {
      status.textContent = "Não deu para gerar o código. Tente de novo.";
      again.hidden = false;
    }
  }

  return {
    element: h("div", { class: "pair-body" }, codeBox, status, again),
    load,
    stop: () => clearInterval(timer),
  };
}
