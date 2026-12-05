import type { LolMatch } from "@screenshare-bot/shared";

/** The texts of a match history entry, in pt-BR, as op.gg and the League client write them. */

const QUEUES: Record<number, string> = {
  0: "Personalizada",
  400: "Normal (Escolha)",
  420: "Ranqueada Solo/Duo",
  430: "Normal (Às Cegas)",
  440: "Ranqueada Flex",
  450: "ARAM",
  490: "Partida Rápida",
  700: "Clash",
  900: "ARURF",
  1700: "Arena",
  1710: "Arena",
  1900: "URF",
};

const MODES: Record<string, string> = { ARAM: "ARAM", CHERRY: "Arena", CLASSIC: "Normal", URF: "URF" };

export function queueName(match: Pick<LolMatch, "queueId" | "gameMode">): string {
  return QUEUES[match.queueId] ?? MODES[match.gameMode] ?? (match.gameMode || "Partida");
}

export function formatDuration(seconds: number): string {
  return `${Math.floor(seconds / 60)}min ${String(seconds % 60).padStart(2, "0")}s`;
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

const plural = (count: number, one: string, many: string) => `há ${count} ${count === 1 ? one : many}`;

/** "há 7 dias", from when the game started. */
export function formatAgo(startedAt: number, now: number): string {
  const elapsed = Math.max(0, now - startedAt);
  if (elapsed < HOUR) return plural(Math.max(1, Math.floor(elapsed / MINUTE)), "minuto", "minutos");
  if (elapsed < DAY) return plural(Math.floor(elapsed / HOUR), "hora", "horas");
  if (elapsed < 7 * DAY) return plural(Math.floor(elapsed / DAY), "dia", "dias");
  if (elapsed < 30 * DAY) return plural(Math.floor(elapsed / (7 * DAY)), "semana", "semanas");
  return plural(Math.floor(elapsed / (30 * DAY)), "mês", "meses");
}

/** "(kills + assists) / deaths", or "Perfeito" without a death. */
export function kdaRatio(match: Pick<LolMatch, "kills" | "deaths" | "assists">): string {
  if (match.deaths === 0) return "Perfeito";
  return `${((match.kills + match.assists) / match.deaths).toFixed(2)}:1 KDA`;
}

/** Share of the team's kills this player took part in, as a whole percentage. */
export function killParticipation(match: Pick<LolMatch, "kills" | "assists" | "teamKills">): number {
  if (match.teamKills <= 0) return 0;
  return Math.min(100, Math.round(((match.kills + match.assists) / match.teamKills) * 100));
}

export function csPerMinute(match: Pick<LolMatch, "cs" | "durationSeconds">): string {
  const minutes = match.durationSeconds / 60;
  return minutes > 0 ? (match.cs / minutes).toFixed(1) : "0.0";
}

export type MatchResult = "win" | "loss" | "remake";

export const matchResult = (match: Pick<LolMatch, "win" | "remake">): MatchResult =>
  match.remake ? "remake" : match.win ? "win" : "loss";

export const RESULT_LABELS: Record<MatchResult, string> = { win: "Vitória", loss: "Derrota", remake: "Refeita" };
