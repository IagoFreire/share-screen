import type { LolState } from "@screenshare-bot/shared";

/**
 * Buzzes the phone as a match moves along. Android has the Vibration API. iPhone browsers
 * have none, but since iOS 18 toggling a switch control gives a light haptic tap, so on
 * iPhone each "buzz" is one or more such taps (iOS may only allow them shortly after a
 * touch on the screen).
 */

const canVibrate = typeof navigator.vibrate === "function";
let iosSwitch: HTMLLabelElement | null = null;

function iosTap(): void {
  if (!iosSwitch) {
    const input = document.createElement("input");
    input.type = "checkbox";
    input.setAttribute("switch", "");
    iosSwitch = document.createElement("label");
    iosSwitch.setAttribute("aria-hidden", "true");
    iosSwitch.style.display = "none";
    iosSwitch.append(input);
    document.body.append(iosSwitch);
  }
  iosSwitch.click();
}

/** Vibration pattern (on, off, on, ...) in milliseconds; on iPhone, one tap per "on". */
function buzz(pattern: number[]): void {
  if (canVibrate) {
    navigator.vibrate(pattern);
    return;
  }
  let at = 0;
  pattern.forEach((ms, index) => {
    if (index % 2 === 0) setTimeout(iosTap, at);
    at += ms;
  });
}

const STEP_PATTERN = [120, 80, 120];
/** Hard enough for a phone on the table: the League client gives 10 seconds to answer. */
const MATCH_FOUND_PATTERN = [600, 200, 600, 200, 600];
const MATCH_FOUND_EVERY_MS = 2500;
/** Stops on its own even if the answer never arrives. */
const MATCH_FOUND_FOR_MS = 12_000;

/** Names the step of the match the player is in; a change of step is worth a buzz. */
export function matchStep(state: LolState | null): string {
  if (!state?.clientOpen) return "closed";
  if (state.readyCheck) return state.readyCheck.response === "None" ? "ready-check" : "ready-answered";
  const draft = state.champSelect;
  if (draft) {
    const action = draft.myAction;
    if (action?.inProgress) return `my-${action.type}`;
    return action ? "draft-waiting" : "draft-locked";
  }
  return state.phase;
}

/** Steps not worth a buzz: they follow straight from what the player just did. */
const QUIET_STEPS = new Set(["closed", "None", "Lobby", "ready-answered", "draft-waiting", "EndOfGame"]);

export function createMatchHaptics(): { update(state: LolState | null): void } {
  let step = "";
  let timer: ReturnType<typeof setInterval> | undefined;

  const stopRepeating = () => {
    clearInterval(timer);
    timer = undefined;
    if (canVibrate) navigator.vibrate(0);
  };

  return {
    update(state) {
      const next = matchStep(state);
      if (next === step) return;
      const first = step === "";
      step = next;
      if (next !== "ready-check") stopRepeating();
      // Opening the app in the middle of a step isn't a change of step.
      if (first || QUIET_STEPS.has(next)) return;

      if (next === "ready-check") {
        const startedAt = Date.now();
        buzz(MATCH_FOUND_PATTERN);
        timer = setInterval(() => {
          if (Date.now() - startedAt > MATCH_FOUND_FOR_MS) stopRepeating();
          else buzz(MATCH_FOUND_PATTERN);
        }, MATCH_FOUND_EVERY_MS);
        return;
      }
      buzz(STEP_PATTERN);
    },
  };
}
