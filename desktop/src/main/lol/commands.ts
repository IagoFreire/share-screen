import type { LolCommand, LolRunePageDraft } from "@screenshare-bot/shared";
import type { LcuRequest } from "./lcu";

/**
 * Turns a command from the phone into League client calls. The command arrives over the
 * network, so every field is checked here: only these fixed endpoints are reachable, with
 * nothing but validated numbers and a trimmed name ever interpolated or forwarded.
 */

const RUNE_PAGE_PERKS = 9;
const MAX_PAGE_NAME = 40;

const isId = (value: unknown): value is number => typeof value === "number" && Number.isSafeInteger(value) && value >= 0;

function parseDraft(value: unknown): LolRunePageDraft | null {
  const page = value as Partial<LolRunePageDraft> | null;
  if (!page || typeof page.name !== "string" || !isId(page.primaryStyleId) || !isId(page.subStyleId)) return null;
  const perks = page.selectedPerkIds;
  if (!Array.isArray(perks) || perks.length !== RUNE_PAGE_PERKS || !perks.every(isId)) return null;
  if (page.id !== undefined && !isId(page.id)) return null;
  const name = page.name.trim().slice(0, MAX_PAGE_NAME);
  if (!name) return null;
  return {
    id: page.id,
    name,
    primaryStyleId: page.primaryStyleId,
    subStyleId: page.subStyleId,
    selectedPerkIds: [...perks],
  };
}

/** A clean copy of the command, or null for anything unknown or malformed. */
export function parseCommand(value: unknown): LolCommand | null {
  const command = value as Record<string, unknown> | null;
  switch (command?.kind) {
    case "accept":
    case "decline":
      return { kind: command.kind };
    case "set-auto-accept":
      return typeof command.enabled === "boolean" ? { kind: command.kind, enabled: command.enabled } : null;
    case "champ-action": {
      const { actionId, championId, lock } = command;
      if (!isId(actionId) || !isId(championId) || typeof lock !== "boolean") return null;
      return { kind: command.kind, actionId, championId, lock };
    }
    case "save-rune-page": {
      const page = parseDraft(command.page);
      return page ? { kind: command.kind, page } : null;
    }
    case "select-rune-page":
    case "delete-rune-page":
      return isId(command.id) ? { kind: command.kind, id: command.id } : null;
    case "set-spells": {
      const { spell1Id, spell2Id } = command;
      if (!isId(spell1Id) || !isId(spell2Id) || spell1Id === 0 || spell2Id === 0 || spell1Id === spell2Id) return null;
      return { kind: command.kind, spell1Id, spell2Id };
    }
    case "bench-swap":
      return isId(command.championId) && command.championId > 0 ? { kind: command.kind, championId: command.championId } : null;
    case "reroll":
      return { kind: command.kind };
    default:
      return null;
  }
}

async function call(request: LcuRequest, method: string, apiPath: string, body?: unknown): Promise<void> {
  const response = await request(method, apiPath, body);
  if (response.status >= 300 || response.status < 200) {
    const detail = (response.body as { message?: unknown } | null)?.message;
    throw new Error(typeof detail === "string" && detail ? detail : `HTTP ${response.status}`);
  }
}

/** `set-auto-accept` is the app's own setting, handled by bridge.ts before this. */
export async function runCommand(
  request: LcuRequest,
  command: Exclude<LolCommand, { kind: "set-auto-accept" }>,
): Promise<void> {
  switch (command.kind) {
    case "accept":
      return call(request, "POST", "/lol-matchmaking/v1/ready-check/accept");
    case "decline":
      return call(request, "POST", "/lol-matchmaking/v1/ready-check/decline");
    case "champ-action":
      return call(request, "PATCH", `/lol-champ-select/v1/session/actions/${command.actionId}`, {
        championId: command.championId,
        ...(command.lock ? { completed: true } : {}),
      });
    case "save-rune-page": {
      const { id, ...page } = command.page;
      const body = { ...page, current: true };
      return id === undefined
        ? call(request, "POST", "/lol-perks/v1/pages", body)
        : call(request, "PUT", `/lol-perks/v1/pages/${id}`, { ...body, id });
    }
    case "select-rune-page":
      return call(request, "PUT", "/lol-perks/v1/currentpage", command.id);
    case "delete-rune-page":
      return call(request, "DELETE", `/lol-perks/v1/pages/${command.id}`);
    case "set-spells":
      return call(request, "PATCH", "/lol-champ-select/v1/session/my-selection", {
        spell1Id: command.spell1Id,
        spell2Id: command.spell2Id,
      });
    case "bench-swap":
      return call(request, "POST", `/lol-champ-select/v1/session/bench/swap/${command.championId}`);
    case "reroll":
      return call(request, "POST", "/lol-champ-select/v1/session/my-selection/reroll");
  }
}
