// Fingerprinted by Vite, like desktop/main.ts's sound, so a changed image is never served stale.
import janjaUrl from "../../../assets/janja.png";
import { h } from "../dom.js";

/**
 * First-run screen. The login itself happens in the user's browser (see the desktop
 * main process's loopbackLogin.ts); this only starts it and reports how it went.
 */
export function renderLoginScreen(
  container: HTMLElement,
  onLogin: () => Promise<void>,
  onCancel: () => void,
  /** Absent on apps before 0.15.0, whose preload has no code login. */
  onCodeLogin?: (code: string) => Promise<void>,
): void {
  const error = h("p", { class: "desk-login-error", role: "alert" });
  const button = h(
    "button",
    { class: "desk-login-btn", type: "button" },
    "Entrar com Discord",
  );
  // Closing the browser tab leaves the login waiting for a redirect that never comes;
  // this gives the user a way out instead of a button locked until the timeout.
  const cancel = h("button", { class: "desk-login-cancel", type: "button", hidden: true }, "Cancelar e tentar de novo");
  cancel.addEventListener("click", onCancel);

  button.addEventListener("click", () => {
    button.disabled = true;
    button.textContent = "Continue no navegador…";
    cancel.hidden = false;
    error.textContent = "";
    onLogin().catch((reason: unknown) => {
      error.textContent = reason instanceof Error ? reason.message : "Não foi possível entrar. Tente de novo.";
      button.disabled = false;
      button.textContent = "Entrar com Discord";
      cancel.hidden = true;
    });
  });

  container.replaceChildren(
    h(
      "main",
      { class: "desk-login" },
      h(
        "div",
        { class: "desk-login-card" },
        h("img", { class: "desk-login-mark", src: janjaUrl, alt: "" }),
        h("h1", { class: "desk-login-title" }, "Bem-vindo à Janja"),
        h(
          "p",
          { class: "desk-login-text" },
          "Entre com sua conta do Discord para assistir e transmitir lives no seu canal de voz.",
        ),
        button,
        cancel,
        error,
        onCodeLogin ? codeLogin(onCodeLogin) : null,
        h("p", { class: "desk-login-note" }, "O login abre no seu navegador e você volta para cá em seguida."),
      ),
    ),
  );
}

/**
 * "Entrar com código": a 6-digit code from the Discord activity (phone button), the
 * phone app or another Janja, instead of a Discord login in the browser.
 */
function codeLogin(onCodeLogin: (code: string) => Promise<void>): HTMLElement {
  const input = h("input", {
    class: "desk-code-input",
    type: "text",
    inputmode: "numeric",
    autocomplete: "one-time-code",
    maxlength: "7",
    placeholder: "000 000",
    "aria-label": "Código de 6 números",
  }) as HTMLInputElement;
  const submit = h("button", { class: "desk-btn-primary", type: "submit" }, "Entrar");
  const error = h("p", { class: "desk-login-error", role: "alert" });
  const form = h(
    "form",
    { class: "desk-code-form", hidden: true },
    h(
      "p",
      { class: "desk-login-note" },
      "Na atividade do Discord ou no app do celular, toque no ícone de celular, gere um código e digite aqui:",
    ),
    h("div", { class: "desk-code-row" }, input, submit),
    error,
  ) as HTMLFormElement;
  const toggle = h("button", { class: "desk-login-cancel", type: "button" }, "Entrar com código");
  toggle.addEventListener("click", () => {
    toggle.hidden = true;
    form.hidden = false;
    input.focus();
  });

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const code = input.value.replace(/\s/g, "");
    if (!/^\d{6}$/.test(code)) {
      error.textContent = "O código tem 6 números.";
      return;
    }
    submit.disabled = true;
    error.textContent = "";
    onCodeLogin(code).catch((reason: unknown) => {
      error.textContent = reason instanceof Error ? reason.message : "Não deu para entrar. Tente de novo.";
      submit.disabled = false;
    });
  });
  return h("div", { class: "desk-code-login" }, toggle, form);
}
