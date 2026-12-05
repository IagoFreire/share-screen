import { describe, expect, test } from "vitest";
import { csPerMinute, formatAgo, formatDuration, kdaRatio, killParticipation, matchResult, queueName } from "./matchFormat";

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

describe("match texts", () => {
  test("names the usual queues and falls back to the mode", () => {
    expect(queueName({ queueId: 420, gameMode: "CLASSIC" })).toBe("Ranqueada Solo/Duo");
    expect(queueName({ queueId: 440, gameMode: "CLASSIC" })).toBe("Ranqueada Flex");
    expect(queueName({ queueId: 9999, gameMode: "ARAM" })).toBe("ARAM");
    expect(queueName({ queueId: 9999, gameMode: "NEWMODE" })).toBe("NEWMODE");
  });

  test("writes the duration as op.gg does", () => {
    expect(formatDuration(32 * 60 + 7)).toBe("32min 07s");
  });

  test("says how long ago, in the largest unit", () => {
    const now = 100 * DAY;
    expect(formatAgo(now - 30 * 1000, now)).toBe("há 1 minuto");
    expect(formatAgo(now - 5 * 60 * MINUTE, now)).toBe("há 5 horas");
    expect(formatAgo(now - 7 * DAY, now)).toBe("há 1 semana");
    expect(formatAgo(now - 3 * DAY, now)).toBe("há 3 dias");
    expect(formatAgo(now - 65 * DAY, now)).toBe("há 2 meses");
  });

  test("computes KDA, kill participation and CS per minute", () => {
    expect(kdaRatio({ kills: 6, deaths: 6, assists: 5 })).toBe("1.83:1 KDA");
    expect(kdaRatio({ kills: 3, deaths: 0, assists: 1 })).toBe("Perfeito");
    expect(killParticipation({ kills: 6, assists: 5, teamKills: 37 })).toBe(30);
    expect(killParticipation({ kills: 0, assists: 0, teamKills: 0 })).toBe(0);
    expect(csPerMinute({ cs: 192, durationSeconds: 32 * 60 + 27 })).toBe("5.9");
  });

  test("tells a remake from a win or a loss", () => {
    expect(matchResult({ win: false, remake: true })).toBe("remake");
    expect(matchResult({ win: true, remake: false })).toBe("win");
    expect(matchResult({ win: false, remake: false })).toBe("loss");
  });
});
