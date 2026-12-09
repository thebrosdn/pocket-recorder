/**
 * PocketRecorder sync server. A Cloudflare Worker in front of one R2 bucket.
 *
 * Accounts: email and password (PBKDF2), signed tokens (HMAC). New accounts
 * need SIGNUP_CODE, so a stranger who finds the URL can't make one.
 *
 * Data, per account:
 *   u/<uid>/manifest.json         { rev, docs: { "<kind>/<id>": { rev, deleted } } }
 *   u/<uid>/docs/<kind>/<id>.json { kind, id, rev, deleted, data }
 *   audio/<uid>/<sha256>          audio files; an R2 lifecycle rule deletes
 *                                 everything under audio/ after 30 days
 * Every change gets the next revision number, so a device asks for
 * "everything after revision N" and never misses or repeats a change.
 */

export interface Env {
  BUCKET: R2Bucket;
  TOKEN_SECRET: string;
  SIGNUP_CODE?: string;
}

interface Account {
  id: string;
  email: string;
  salt: string;
  hash: string;
  iterations: number;
  createdAt: number;
}

interface Manifest {
  rev: number;
  docs: Record<string, { rev: number; deleted: boolean }>;
}

interface Doc {
  kind: string;
  id: string;
  rev: number;
  deleted: boolean;
  data: unknown;
}

const KINDS = new Set(["category", "page", "recording", "segments", "task", "question"]);
const TOKEN_DAYS = 365;
const PBKDF2_ITERATIONS = 100_000; // the most Workers allow
const MAX_PUSH = 500;
const MAX_PULL = 300;
const MAX_AUDIO = 500 * 1024 * 1024;

class HttpError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    try {
      return await route(req, env);
    } catch (e) {
      if (e instanceof HttpError) return json({ error: e.message }, e.status);
      console.error(e);
      return json({ error: "Server error" }, 500);
    }
  },
};

async function route(req: Request, env: Env): Promise<Response> {
  const url = new URL(req.url);
  const path = url.pathname.replace(/\/+$/, "");
  const m = req.method;

  if (m === "GET" && path === "") return json({ ok: true, service: "pocketrec-sync" });
  if (m === "POST" && path === "/signup") return signup(req, env);
  if (m === "POST" && path === "/login") return login(req, env);

  const uid = await authenticate(req, env);
  if (m === "POST" && path === "/refresh") return json(await session(env, uid));
  if (m === "GET" && path === "/changes") return changes(env, uid, Number(url.searchParams.get("since") ?? 0));
  if (m === "POST" && path === "/push") return push(req, env, uid);

  const audio = path.match(/^\/audio\/([0-9a-f]{64})$/);
  if (audio) {
    const key = `audio/${uid}/${audio[1]}`;
    if (m === "HEAD") {
      const o = await env.BUCKET.head(key);
      return new Response(null, { status: o ? 200 : 404 });
    }
    if (m === "GET") {
      const o = await env.BUCKET.get(key);
      if (!o) throw new HttpError(404, "That audio isn't in the cloud (it may have expired).");
      return new Response(o.body, { headers: { "content-type": "application/octet-stream", "content-length": String(o.size) } });
    }
    if (m === "PUT") {
      const len = Number(req.headers.get("content-length") ?? 0);
      if (!len || len > MAX_AUDIO) throw new HttpError(413, "Audio file is empty or too large.");
      await env.BUCKET.put(key, req.body);
      return json({ ok: true });
    }
  }
  throw new HttpError(404, "Not found");
}

// ---------------------------------------------------------------- accounts

async function readBody(req: Request): Promise<Record<string, unknown>> {
  try {
    return (await req.json()) as Record<string, unknown>;
  } catch {
    throw new HttpError(400, "Expected JSON");
  }
}

function credentials(b: Record<string, unknown>) {
  const email = String(b.email ?? "").trim().toLowerCase();
  const password = String(b.password ?? "");
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) throw new HttpError(400, "Enter a valid email address.");
  if (password.length < 8) throw new HttpError(400, "Passwords need at least 8 characters.");
  return { email, password };
}

const accountKey = async (email: string) => `accounts/${await sha256Hex(email)}.json`;

async function signup(req: Request, env: Env) {
  const b = await readBody(req);
  const { email, password } = credentials(b);
  if (env.SIGNUP_CODE && String(b.code ?? "") !== env.SIGNUP_CODE) throw new HttpError(403, "That sign-up code is wrong.");
  const key = await accountKey(email);
  const salt = randomHex(16);
  const account: Account = {
    id: crypto.randomUUID(),
    email,
    salt,
    hash: await hashPassword(password, salt, PBKDF2_ITERATIONS),
    iterations: PBKDF2_ITERATIONS,
    createdAt: Date.now(),
  };
  // onlyIf with no etag match fails when the key already exists.
  const put = await env.BUCKET.put(key, JSON.stringify(account), { onlyIf: { etagDoesNotMatch: "*" } });
  if (!put) throw new HttpError(409, "An account with that email already exists. Sign in instead.");
  return json(await session(env, account.id, email));
}

async function login(req: Request, env: Env) {
  const { email, password } = credentials(await readBody(req));
  const o = await env.BUCKET.get(await accountKey(email));
  const account = o ? ((await o.json()) as Account) : null;
  const hash = await hashPassword(password, account?.salt ?? "00", account?.iterations ?? PBKDF2_ITERATIONS);
  if (!account || !timingSafeEqual(hash, account.hash)) throw new HttpError(401, "Wrong email or password.");
  return json(await session(env, account.id, account.email));
}

async function session(env: Env, uid: string, email?: string) {
  const exp = Date.now() + TOKEN_DAYS * 86_400_000;
  const body = `${uid}.${exp}`;
  return { token: `${body}.${await hmac(env.TOKEN_SECRET, body)}`, userId: uid, email, expiresAt: exp };
}

async function authenticate(req: Request, env: Env): Promise<string> {
  const token = (req.headers.get("authorization") ?? "").replace(/^Bearer\s+/i, "");
  const [uid, exp, sig] = token.split(".");
  if (!uid || !exp || !sig) throw new HttpError(401, "Sign in again.");
  if (!timingSafeEqual(sig, await hmac(env.TOKEN_SECRET, `${uid}.${exp}`)) || Number(exp) < Date.now())
    throw new HttpError(401, "Your sign-in has expired. Sign in again.");
  return uid;
}

// ---------------------------------------------------------------- sync

async function readManifest(env: Env, uid: string): Promise<{ m: Manifest; etag: string | null }> {
  const o = await env.BUCKET.get(`u/${uid}/manifest.json`);
  if (!o) return { m: { rev: 0, docs: {} }, etag: null };
  return { m: (await o.json()) as Manifest, etag: o.etag };
}

async function changes(env: Env, uid: string, since: number) {
  const { m } = await readManifest(env, uid);
  const pending = Object.entries(m.docs)
    .filter(([, d]) => d.rev > since)
    .sort((a, b) => a[1].rev - b[1].rev);
  const page = pending.slice(0, MAX_PULL);
  const docs: Doc[] = [];
  for (const [key, d] of page) {
    const [kind, ...rest] = key.split("/");
    const id = rest.join("/");
    if (d.deleted) {
      docs.push({ kind, id, rev: d.rev, deleted: true, data: null });
      continue;
    }
    const o = await env.BUCKET.get(`u/${uid}/docs/${key}.json`);
    if (o) docs.push((await o.json()) as Doc);
  }
  const more = pending.length > page.length;
  // Without more, the client can jump to the latest revision.
  return json({ rev: more ? page[page.length - 1][1].rev : m.rev, more, docs });
}

async function push(req: Request, env: Env, uid: string) {
  const b = await readBody(req);
  const incoming = Array.isArray(b.docs) ? (b.docs as Partial<Doc>[]) : [];
  if (incoming.length > MAX_PUSH) throw new HttpError(413, `Send at most ${MAX_PUSH} changes at a time.`);
  for (const d of incoming) {
    if (!KINDS.has(String(d.kind)) || !d.id || String(d.id).includes("/"))
      throw new HttpError(400, `Bad change: ${d.kind}/${d.id}`);
  }
  // Optimistic lock on the manifest: retry if another device pushed meanwhile.
  for (let attempt = 0; attempt < 8; attempt++) {
    const { m, etag } = await readManifest(env, uid);
    const writes: Doc[] = incoming.map((d) => ({
      kind: String(d.kind),
      id: String(d.id),
      rev: ++m.rev,
      deleted: !!d.deleted,
      data: d.deleted ? null : d.data ?? null,
    }));
    await Promise.all(
      writes.map((d) => {
        const key = `u/${uid}/docs/${d.kind}/${d.id}.json`;
        return d.deleted ? env.BUCKET.delete(key) : env.BUCKET.put(key, JSON.stringify(d));
      }),
    );
    for (const d of writes) m.docs[`${d.kind}/${d.id}`] = { rev: d.rev, deleted: d.deleted };
    const ok = await env.BUCKET.put(`u/${uid}/manifest.json`, JSON.stringify(m), {
      onlyIf: etag ? { etagMatches: etag } : { etagDoesNotMatch: "*" },
    });
    if (ok) return json({ rev: m.rev, revs: writes.map((d) => d.rev) });
    await new Promise((r) => setTimeout(r, 50 + Math.random() * 200));
  }
  throw new HttpError(503, "Too many devices syncing at once. Try again.");
}

// ---------------------------------------------------------------- crypto

const enc = new TextEncoder();

function hex(buf: ArrayBuffer) {
  return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function randomHex(bytes: number) {
  return hex(crypto.getRandomValues(new Uint8Array(bytes)).buffer as ArrayBuffer);
}

async function sha256Hex(s: string) {
  return hex(await crypto.subtle.digest("SHA-256", enc.encode(s)));
}

async function hashPassword(password: string, saltHex: string, iterations: number) {
  const key = await crypto.subtle.importKey("raw", enc.encode(password), "PBKDF2", false, ["deriveBits"]);
  const salt = new Uint8Array(saltHex.match(/../g)!.map((h) => parseInt(h, 16)));
  return hex(await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt, iterations }, key, 256));
}

async function hmac(secret: string, data: string) {
  if (!secret || secret.length < 16) throw new HttpError(500, "The server's TOKEN_SECRET is not set.");
  const key = await crypto.subtle.importKey("raw", enc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return hex(await crypto.subtle.sign("HMAC", key, enc.encode(data)));
}

function timingSafeEqual(a: string, b: string) {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

function json(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}
