import { mkdtemp, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, expect, test } from "vitest";
import { createMatchPush, matchFoundNotice, parseSubscription } from "./matchPush.js";

const KEYS = {
  p256dh: "BNcRdreALRFXTkOOUHK1EtK2wtaz5Ry4YfYCA_0QTpQtUbVlUls0VJXg7A8u-Ts1XbjhazAkj7I99e8QcYP7DkM",
  auth: "tBHItJI5svbpez7KI4CCXg",
};
const apple = (id: string) => ({ endpoint: `https://web.push.apple.com/${id}`, keys: KEYS });

async function setup(fail: Record<string, number> = {}) {
  const dir = await mkdtemp(path.join(tmpdir(), "janja-push-"));
  const filePath = path.join(dir, "push.json");
  const sent: { endpoint: string; payload: string }[] = [];
  const push = createMatchPush({
    filePath,
    subject: "https://example.com",
    send: (async (subscription: { endpoint: string }, payload: string) => {
      const status = fail[subscription.endpoint];
      if (status) throw Object.assign(new Error("push service said no"), { statusCode: status });
      sent.push({ endpoint: subscription.endpoint, payload });
    }) as never,
  });
  return { push, sent, filePath };
}

describe("match push", () => {
  test("accepts only subscriptions from known push services", () => {
    expect(parseSubscription(apple("a"))).toEqual(apple("a"));
    expect(parseSubscription({ endpoint: "https://fcm.googleapis.com/fcm/send/x", keys: KEYS })).not.toBeNull();
    // Anything else would make the relay send requests wherever a phone said.
    expect(parseSubscription({ endpoint: "https://evil.example/x", keys: KEYS })).toBeNull();
    expect(parseSubscription({ endpoint: "http://web.push.apple.com/x", keys: KEYS })).toBeNull();
    expect(parseSubscription({ endpoint: "https://web.push.apple.com/x", keys: { p256dh: "<script>", auth: "x" } })).toBeNull();
    expect(parseSubscription("nope")).toBeNull();
  });

  test("notifies only the account's own phones", async () => {
    const { push, sent } = await setup();
    await push.subscribe("alice", apple("alice-phone"));
    await push.subscribe("bob", apple("bob-phone"));

    await push.notify("alice", matchFoundNotice(false));

    expect(sent.map((entry) => entry.endpoint)).toEqual(["https://web.push.apple.com/alice-phone"]);
    expect(JSON.parse(sent[0]!.payload)).toMatchObject({ title: "Partida encontrada!", tag: "match-found" });
  });

  test("moves a phone to whoever subscribed it last", async () => {
    const { push, sent } = await setup();
    await push.subscribe("alice", apple("shared"));
    await push.subscribe("bob", apple("shared"));

    await push.notify("alice", matchFoundNotice(false));
    await push.notify("bob", matchFoundNotice(true));

    expect(sent).toHaveLength(1);
    expect(JSON.parse(sent[0]!.payload).body).toContain("aceitou");
  });

  test("forgets a phone the push service says is gone", async () => {
    const { push, sent } = await setup({ "https://web.push.apple.com/old": 410 });
    await push.subscribe("alice", apple("old"));
    await push.subscribe("alice", apple("new"));

    await push.notify("alice", matchFoundNotice(false));
    await push.notify("alice", matchFoundNotice(false));

    expect(sent.map((entry) => entry.endpoint)).toEqual([
      "https://web.push.apple.com/new",
      "https://web.push.apple.com/new",
    ]);
  });

  test("keeps its key pair and subscriptions in the file", async () => {
    const { push, filePath } = await setup();
    const key = await push.publicKey();
    await push.subscribe("alice", apple("a"));
    await push.unsubscribe("alice", "https://web.push.apple.com/a");
    await push.subscribe("alice", apple("b"));

    const saved = JSON.parse(await readFile(filePath, "utf8"));
    expect(saved.vapid.publicKey).toBe(key);
    expect(saved.subscriptions.alice).toEqual([apple("b")]);

    const reopened = createMatchPush({ filePath, subject: "https://example.com" });
    expect(await reopened.publicKey()).toBe(key);
  });
});
