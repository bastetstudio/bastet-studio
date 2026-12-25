// The "new version" email to license holders, sent once per release by the release workflow
// (scripts/announce-release.py), so people hear about an update without checking the changelog.
//
// POST (header x-announce-token: RELEASE_ANNOUNCE_TOKEN)
//   { version: "1.4.0", changes: ["…", …], test_to?: "a@b.c" }
//   → { sent, failed, skipped? }
//   The changes are the release's bullets as the changelog lists them (scripts/gen-releases.py);
//   the email shows the first few, like the changelog digest, and links to the full list.
//   `test_to`: send only to that address and record nothing (a dry run to see the email).
//   A version already in `release_announcements` is not sent again ({ skipped: "already sent" }).
//   The email is the Resend Template `release-announcement` (template.ts), filled with variables.
//
// POST { action: "install_template" } (same header) → creates or replaces that template from
//   template.ts and publishes it. Between installs it can be edited in Resend's dashboard.
//
// POST { action: "install_rebrand" } → the same for the one-time rename email (rebrand.ts).
// POST { action: "rebrand", test_to?, confirm? } → sends that email, once ever. A real send needs
//   confirm: true and is refused until bastet.studio is live and screenforge.studio redirects to
//   it. Until it is sent, release emails are held ({ skipped }), so nobody hears the new name
//   from a "version is out" email first.
//
// GET ?u=<email>&s=<signature> → the unsubscribe link in every email: the address goes into
//   `email_optouts` and gets no more of these (purchase and sign-in emails still go out). Mail
//   clients' one-click unsubscribe (List-Unsubscribe-Post) POSTs to the same link. The links carry
//   no JWT, so the function is deployed with --no-verify-jwt; sending needs the token instead.
//
// Who: every address with a lifetime license or a monthly one that has not expired, once each,
// minus the opt-outs. Sent through Resend's batch API, 100 a call, one email per address.
import { serve } from "https://deno.land/std@0.190.0/http/server.ts";
import { createClient } from "https://esm.sh/@supabase/supabase-js@2.57.2";
import * as rebrand from "./rebrand.ts";
import { ALIAS, HTML, SLOTS, TEXT, VARIABLES } from "./template.ts";

const SITE = "https://screenforge.studio";
const BATCH = 100;
const VERSION = /^\d+\.\d+\.\d+$/;
const EMAIL = /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/;

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
const page = (title: string, text: string) =>
  new Response(
    `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${title}</title><body style="font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1rem;color:#222"><h1 style="font-size:1.4rem">${title}</h1><p>${text}</p><p><a href="${SITE}">screenforge.studio</a></p></body>`,
    { headers: { "Content-Type": "text/html; charset=utf-8" } },
  );
const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

async function sign(email: string): Promise<string> {
  const secret = Deno.env.get("RELEASE_ANNOUNCE_TOKEN") ?? "";
  const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(`unsubscribe:${secret}`), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const mac = new Uint8Array(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(email)));
  return Array.from(mac.slice(0, 16), (b) => b.toString(16).padStart(2, "0")).join("");
}

function unsubscribeUrl(email: string, sig: string) {
  const base = `${Deno.env.get("SUPABASE_URL")}/functions/v1/release-announce`;
  return `${base}?u=${encodeURIComponent(email)}&s=${sig}`;
}

// The template's variables for one recipient: the first changes in the slots, the rest counted.
// Backticks (code spans on the changelog) are dropped: the slots are plain text.
function variables(version: string, changes: string[], unsubscribe: string) {
  const list = changes.length ? changes : ["Fixes and smaller improvements."];
  const shown = list.slice(0, SLOTS);
  const more = changes.length - shown.length;
  const url = `${SITE}/changelog/v${version}/`;
  const v: Record<string, string> = {
    VERSION: version,
    MORE: more > 0 ? `…and ${more} more on the changelog` : "",
    CHANGELOG_URL: url,
    DOWNLOAD_URL: `${SITE}/download`,
    OPTOUT_URL: unsubscribe,
  };
  for (let i = 0; i < SLOTS; i++) v[`CHANGE_${i + 1}`] = shown[i] ? `•  ${shown[i].replace(/`/g, "")}`.slice(0, 2000) : "";
  return v;
}

const resend = (api: string, method: string, path: string, body?: unknown) =>
  fetch(`https://api.resend.com${path}`, {
    method,
    headers: { Authorization: `Bearer ${api}`, "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });

// Create the Resend Template from template.ts, or replace the one there, and publish it.
async function installTemplate(api: string, def: { name: string; alias: string; html: string; text: string; variables: unknown }) {
  const exists = (await resend(api, "GET", `/templates/${def.alias}`)).ok;
  const r = exists ? await resend(api, "PATCH", `/templates/${def.alias}`, def) : await resend(api, "POST", "/templates", def);
  if (!r.ok) return { error: `${exists ? "update" : "create"} failed: ${r.status} ${await r.text()}` };
  const pub = await resend(api, "POST", `/templates/${def.alias}/publish`);
  if (!pub.ok) return { error: `publish failed: ${pub.status} ${await pub.text()}` };
  return { installed: def.alias, updated: exists };
}

// Every address with a license in force, once each, minus the opt-outs.
// deno-lint-ignore no-explicit-any
async function licenseHolders(db: any): Promise<string[] | null> {
  const today = new Date().toISOString().slice(0, 10);
  const { data: rows, error } = await db.from("licenses").select("email, plan, expires_at");
  if (error) { console.error("licenses", error); return null; }
  const { data: outs, error: outsError } = await db.from("email_optouts").select("email");
  // without the opt-outs, people who unsubscribed would be emailed
  if (outsError) { console.error("optouts", outsError); return null; }
  const optedOut = new Set((outs ?? []).map((o: { email: string }) => o.email));
  const active = (rows ?? []).filter((r: { plan: string; expires_at: string | null }) => r.plan === "lifetime" || !r.expires_at || r.expires_at >= today);
  return [...new Set<string>(active.map((r: { email: string }) => r.email.trim().toLowerCase()))].filter((e) => EMAIL.test(e) && !optedOut.has(e));
}

// One email per address from a template, 100 a call.
async function sendAll(api: string, recipients: string[], from: string, subject: string, alias: string, vars: (unsubscribe: string) => Record<string, string>) {
  let sent = 0, failed = 0;
  for (let i = 0; i < recipients.length; i += BATCH) {
    const emails = await Promise.all(recipients.slice(i, i + BATCH).map(async (to) => {
      const unsubscribe = unsubscribeUrl(to, await sign(to));
      return { from, to: [to], subject, template: { id: alias, variables: vars(unsubscribe) }, headers: { "List-Unsubscribe": `<${unsubscribe}>`, "List-Unsubscribe-Post": "List-Unsubscribe=One-Click" } };
    }));
    const r = await resend(api, "POST", "/emails/batch", emails);
    if (r.ok) sent += emails.length;
    else { failed += emails.length; console.error("resend batch", r.status, await r.text()); }
  }
  return { sent, failed };
}

// The one-time rename email.
// deno-lint-ignore no-explicit-any
async function sendRebrand(db: any, api: string, testTo: string, confirm: boolean): Promise<Response> {
  if (!(await resend(api, "GET", `/templates/${rebrand.ALIAS}`)).ok) return json({ error: `Resend template ${rebrand.ALIAS} not found: install it first ({ action: "install_rebrand" })` }, 500);
  const send = (to: string[]) => sendAll(api, to, rebrand.FROM, rebrand.SUBJECT, rebrand.ALIAS, (u) => ({ OPTOUT_URL: u }));
  if (testTo) return json({ ...(await send([testTo])), test: true });

  const missing = await rebrand.cutoverMissing();
  if (missing) return json({ error: `not sent: ${missing}` }, 409);
  const recipients = await licenseHolders(db);
  if (!recipients) return json({ error: "could not read the recipients" }, 500);
  if (!confirm) return json({ sent: 0, would_send: recipients.length, note: "nothing sent; confirm: true sends it" });
  // claim it first, so two runs at once cannot both send
  const { error: claim } = await db.from("release_announcements").insert({ version: rebrand.CLAIM });
  if (claim) {
    if (claim.code === "23505") return json({ sent: 0, failed: 0, skipped: "already sent" });
    console.error("claim", claim);
    return json({ error: "could not record the email" }, 500);
  }
  const result = await send(recipients);
  // nothing went out: it may be tried again
  if (result.sent === 0) await db.from("release_announcements").delete().eq("version", rebrand.CLAIM);
  else await db.from("release_announcements").update({ recipients: result.sent, failed: result.failed }).eq("version", rebrand.CLAIM);
  return json(result);
}

serve(async (req) => {
  const db = createClient(Deno.env.get("SUPABASE_URL") ?? "", Deno.env.get("SUPABASE_SERVICE_ROLE_KEY") ?? "", { auth: { persistSession: false } });

  // ── unsubscribe link (GET from the email, or a mail client's one-click POST to it) ──
  const q = new URL(req.url).searchParams;
  if (req.method === "GET" || q.has("u")) {
    const email = (q.get("u") ?? "").trim().toLowerCase();
    if (!EMAIL.test(email) || q.get("s") !== (await sign(email))) return page("Link not valid", "This unsubscribe link is not complete. Use the link from the email, or write to support@screenforge.studio.");
    const { error } = await db.from("email_optouts").upsert({ email });
    if (error) { console.error("optout", error); return page("Something went wrong", "Try the link again in a moment."); }
    return page("Unsubscribed", `${esc(email)} gets no more Bastet Studio update emails. Emails about your license still arrive.`);
  }
  if (req.method !== "POST") return json({ error: "POST or GET only" }, 405);

  // ── send ──
  const token = Deno.env.get("RELEASE_ANNOUNCE_TOKEN");
  if (!token || req.headers.get("x-announce-token") !== token) return json({ error: "not allowed" }, 401);
  const api = Deno.env.get("RESEND_API_KEY");
  if (!api) return json({ error: "RESEND_API_KEY not set" }, 500);
  const body = await req.json().catch(() => ({}));
  if (body.action === "install_template") {
    const r = await installTemplate(api, { name: "Release announcement", alias: ALIAS, html: HTML, text: TEXT, variables: VARIABLES });
    return json(r, "error" in r ? 502 : 200);
  }
  if (body.action === "install_rebrand") {
    const r = await installTemplate(api, { name: "Rename to Bastet Studio (one time)", alias: rebrand.ALIAS, html: rebrand.HTML, text: rebrand.TEXT, variables: rebrand.VARIABLES });
    return json(r, "error" in r ? 502 : 200);
  }
  const testTo = typeof body.test_to === "string" ? body.test_to.trim().toLowerCase() : "";
  if (testTo && !EMAIL.test(testTo)) return json({ error: "test_to is not an email address" }, 400);
  if (body.action === "rebrand") return await sendRebrand(db, api, testTo, body.confirm === true);
  if (body.action !== undefined) return json({ error: "unknown action" }, 400);
  // the template must be there before a version is claimed, or every email would fail
  if (!(await resend(api, "GET", `/templates/${ALIAS}`)).ok) return json({ error: `Resend template ${ALIAS} not found: install it first ({ action: "install_template" })` }, 500);
  const version = typeof body.version === "string" ? body.version.replace(/^v/, "") : "";
  if (!VERSION.test(version)) return json({ error: "version must be X.Y.Z" }, 400);
  const changes: string[] = Array.isArray(body.changes) ? body.changes.filter((c: unknown) => typeof c === "string" && c.trim()).map((c: string) => c.trim().slice(0, 300)).slice(0, 100) : [];

  let recipients: string[];
  if (testTo) {
    recipients = [testTo];
  } else {
    const { data: renamed, error: renamedError } = await db.from("release_announcements").select("version").eq("version", rebrand.CLAIM).maybeSingle();
    if (renamedError) { console.error("rebrand", renamedError); return json({ error: "could not check the rename email" }, 500); }
    if (!renamed) return json({ sent: 0, failed: 0, skipped: "held: the rename email has not been sent yet" });
    // claim the version first, so two runs at once cannot both send
    const { error: claim } = await db.from("release_announcements").insert({ version });
    if (claim) {
      if (claim.code === "23505") return json({ sent: 0, failed: 0, skipped: "already sent" });
      console.error("claim", claim);
      return json({ error: "could not record the announcement" }, 500);
    }
    const holders = await licenseHolders(db);
    if (!holders) { await db.from("release_announcements").delete().eq("version", version); return json({ error: "could not read the recipients" }, 500); }
    recipients = holders;
  }

  const from = Deno.env.get("ANNOUNCE_FROM_EMAIL") ?? Deno.env.get("LICENSE_FROM_EMAIL") ?? "Bastet Studio <hello@screenforge.studio>";
  const { sent, failed } = await sendAll(api, recipients, from, `Bastet Studio ${version} is out`, ALIAS, (u) => variables(version, changes, u));
  if (!testTo) await db.from("release_announcements").update({ recipients: sent, failed }).eq("version", version);
  return json({ sent, failed, ...(testTo ? { test: true } : {}) });
});
