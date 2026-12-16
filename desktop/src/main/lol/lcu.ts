import { readFile } from "node:fs/promises";
import https from "node:https";
import path from "node:path";

/**
 * The League client's local API (LCU). The client writes a "lockfile" with the port and
 * password of an HTTPS server on 127.0.0.1, with a self-signed certificate.
 */

export interface LcuCredentials {
  port: number;
  password: string;
}

export interface LcuResponse {
  status: number;
  body: unknown;
}

export type LcuRequest = (method: string, apiPath: string, body?: unknown) => Promise<LcuResponse>;

const REQUEST_TIMEOUT_MS = 5000;
/**
 * The client is asked several times a second: keep its connections open instead of a new
 * TLS handshake for every request (costly for us and for the client).
 */
const lcuAgent = new https.Agent({ keepAlive: true, maxSockets: 4, rejectUnauthorized: false });
const PRODUCT_SETTINGS = "Riot Games/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml";

/** `LeagueClient:<pid>:<port>:<password>:https`, or null for anything else. */
export function parseLockfile(content: string): LcuCredentials | null {
  const [name, , rawPort, password] = content.trim().split(":");
  const port = Number(rawPort);
  if (name !== "LeagueClient" || !Number.isInteger(port) || port <= 0 || port > 65535 || !password) return null;
  return { port, password };
}

/** The install folder as Riot's installer records it. */
export function parseInstallPath(yaml: string): string | null {
  return /^product_install_full_path:\s*"?([^"\r\n]+)"?/m.exec(yaml)?.[1]?.trim() ?? null;
}

async function readText(file: string): Promise<string | null> {
  try {
    return await readFile(file, "utf8");
  } catch {
    return null;
  }
}

async function installDirectories(env: NodeJS.ProcessEnv): Promise<string[]> {
  const programData = env.PROGRAMDATA ?? "C:/ProgramData";
  const settings = await readText(path.join(programData, PRODUCT_SETTINGS));
  const recorded = settings ? parseInstallPath(settings) : null;
  return [env.LOL_INSTALL_DIR, recorded, "C:/Riot Games/League of Legends"].filter((dir): dir is string => !!dir);
}

/** Null while the League client is closed (no lockfile). */
export async function findLcuCredentials(env: NodeJS.ProcessEnv = process.env): Promise<LcuCredentials | null> {
  for (const directory of await installDirectories(env)) {
    const content = await readText(path.join(directory, "lockfile"));
    const credentials = content ? parseLockfile(content) : null;
    if (credentials) return credentials;
  }
  return null;
}

function parseBody(text: string): unknown {
  try {
    return text ? JSON.parse(text) : null;
  } catch {
    return null;
  }
}

export function createLcuRequest(credentials: LcuCredentials): LcuRequest {
  const authorization = `Basic ${Buffer.from(`riot:${credentials.password}`).toString("base64")}`;

  return (method, apiPath, body) =>
    new Promise((resolve, reject) => {
      const payload = body === undefined ? undefined : JSON.stringify(body);
      const request = https.request(
        {
          host: "127.0.0.1",
          port: credentials.port,
          method,
          path: apiPath,
          agent: lcuAgent,
          // The client's certificate is self-signed. Loopback only, never a remote host.
          rejectUnauthorized: false,
          timeout: REQUEST_TIMEOUT_MS,
          headers: {
            Authorization: authorization,
            Accept: "application/json",
            ...(payload ? { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(payload) } : {}),
          },
        },
        (response) => {
          const chunks: Buffer[] = [];
          response.on("data", (chunk: Buffer) => chunks.push(chunk));
          response.on("end", () => {
            resolve({ status: response.statusCode ?? 0, body: parseBody(Buffer.concat(chunks).toString("utf8")) });
          });
        },
      );
      request.on("timeout", () => request.destroy(new Error("LCU request timed out.")));
      request.on("error", reject);
      request.end(payload);
    });
}
