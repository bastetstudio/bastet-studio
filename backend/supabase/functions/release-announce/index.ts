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

const SITE = "https://screenforge.studio";
// how many changes the email lists before "and n more", as on the changelog digest
const SHOWN = 6;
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
// `code` spans as on the changelog
const inline = (s: string) => esc(s).replace(/`([^`]+)`/g, "<code>$1</code>");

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

function message(version: string, changes: string[], unsubscribe: string) {
  const shown = changes.slice(0, SHOWN);
  const more = changes.length - shown.length;
  const url = `${SITE}/changelog/v${version}/`;
  const download = `${SITE}/download`;
  const subject = `ScreenForge ${version} is out`;
  const list = shown.length ? shown : ["Fixes and smaller improvements."];
  const text = [
    `ScreenForge ${version} is out.`,
    "",
    "What's new:",
    ...list.map((c) => `- ${c}`),
    ...(more > 0 ? [`…and ${more} more: ${url}`] : [`All the details: ${url}`]),
    "",
    "ScreenForge tells you about the update when you open it, or download it here:",
    download,
    "",
    "Thanks for using ScreenForge.",
    "",
    "--",
    `You get this because you have a ScreenForge license. No more update emails: ${unsubscribe}`,
  ].join("\n");
  const html = `<div style="font:15px/1.55 -apple-system,system-ui,'Segoe UI',sans-serif;color:#1d1d1f;max-width:34rem">
<h1 style="font-size:20px;margin:0 0 12px">ScreenForge ${esc(version)} is out</h1>
<p style="margin:0 0 6px">What's new:</p>
<ul style="margin:0 0 12px;padding-left:20px">${list.map((c) => `<li style="margin:2px 0">${inline(c)}</li>`).join("")}</ul>
<p style="margin:0 0 16px"><a href="${url}">${more > 0 ? `See all ${changes.length} changes` : "Read it on the changelog"}</a></p>
<p style="margin:0 0 16px">ScreenForge tells you about the update when you open it, or <a href="${download}">download it here</a>.</p>
<p style="margin:0 0 24px">Thanks for using ScreenForge.</p>
<p style="font-size:12px;color:#86868b;margin:0">You get this because you have a ScreenForge license. <a href="${unsubscribe}" style="color:#86868b">No more update emails</a>.</p>
</div>`;
  return { subject, text, html };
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
    return page("Unsubscribed", `${esc(email)} gets no more ScreenForge update emails. Emails about your license still arrive.`);
  }
  if (req.method !== "POST") return json({ error: "POST or GET only" }, 405);

  // ── send ──
  const token = Deno.env.get("RELEASE_ANNOUNCE_TOKEN");
  if (!token || req.headers.get("x-announce-token") !== token) return json({ error: "not allowed" }, 401);
  const api = Deno.env.get("RESEND_API_KEY");
  if (!api) return json({ error: "RESEND_API_KEY not set" }, 500);
  const body = await req.json().catch(() => ({}));
  const version = typeof body.version === "string" ? body.version.replace(/^v/, "") : "";
  if (!VERSION.test(version)) return json({ error: "version must be X.Y.Z" }, 400);
  const changes: string[] = Array.isArray(body.changes) ? body.changes.filter((c: unknown) => typeof c === "string" && c.trim()).map((c: string) => c.trim().slice(0, 300)).slice(0, 100) : [];
  const testTo = typeof body.test_to === "string" ? body.test_to.trim().toLowerCase() : "";
  if (testTo && !EMAIL.test(testTo)) return json({ error: "test_to is not an email address" }, 400);

  let recipients: string[];
  if (testTo) {
    recipients = [testTo];
  } else {
    // claim the version first, so two runs at once cannot both send
    const { error: claim } = await db.from("release_announcements").insert({ version });
    if (claim) {
      if (claim.code === "23505") return json({ sent: 0, failed: 0, skipped: "already sent" });
      console.error("claim", claim);
      return json({ error: "could not record the announcement" }, 500);
    }
    const today = new Date().toISOString().slice(0, 10);
    const { data: rows, error } = await db.from("licenses").select("email, plan, expires_at");
    if (error) { console.error("licenses", error); await db.from("release_announcements").delete().eq("version", version); return json({ error: "could not read licenses" }, 500); }
    const { data: outs } = await db.from("email_optouts").select("email");
    const optedOut = new Set((outs ?? []).map((o: { email: string }) => o.email));
    const active = (rows ?? []).filter((r: { plan: string; expires_at: string | null }) => r.plan === "lifetime" || !r.expires_at || r.expires_at >= today);
    recipients = [...new Set(active.map((r: { email: string }) => r.email.trim().toLowerCase()))].filter((e) => EMAIL.test(e) && !optedOut.has(e));
  }

  const from = Deno.env.get("ANNOUNCE_FROM_EMAIL") ?? Deno.env.get("LICENSE_FROM_EMAIL") ?? "ScreenForge <hello@screenforge.studio>";
  let sent = 0, failed = 0;
  for (let i = 0; i < recipients.length; i += BATCH) {
    const emails = await Promise.all(recipients.slice(i, i + BATCH).map(async (to) => {
      const unsubscribe = unsubscribeUrl(to, await sign(to));
      const m = message(version, changes, unsubscribe);
      return { from, to: [to], subject: m.subject, text: m.text, html: m.html, headers: { "List-Unsubscribe": `<${unsubscribe}>`, "List-Unsubscribe-Post": "List-Unsubscribe=One-Click" } };
    }));
    const r = await fetch("https://api.resend.com/emails/batch", {
      method: "POST",
      headers: { Authorization: `Bearer ${api}`, "Content-Type": "application/json" },
      body: JSON.stringify(emails),
    });
    if (r.ok) sent += emails.length;
    else { failed += emails.length; console.error("resend batch", r.status, await r.text()); }
  }
  if (!testTo) await db.from("release_announcements").update({ recipients: sent, failed }).eq("version", version);
  return json({ sent, failed, ...(testTo ? { test: true } : {}) });
});
