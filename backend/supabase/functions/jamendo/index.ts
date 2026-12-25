// Jamendo music for Audio → Find music, searched through Openverse (api.openverse.org), an open
// index of Creative Commons media that includes Jamendo's catalogue. Since late November 2026
// Jamendo's own API answers every search, order and licence filter with an empty "success", so
// the search runs on Openverse; the tracks, their MP3s, covers and pages are still Jamendo's.
// The request and reply are what the app has always used, so the app is unchanged:
// { query, page, instrumental, noncommercial }
//   → { results: [{ id, name, artist, duration, image, download, licenseUrl, shareUrl }], totalPages }
//     (an empty query lists tracks without a search; Openverse has no popularity order)
// `id` is Jamendo's track id, so files (`jamendo_<id>.mp3`) and favourites stay the same.
// Each page holds the top 5 tracks.
// `instrumental` is accepted but not applied: Openverse has no vocal/instrumental filter.
//
// Licences: background music is synchronised with a video, which every Creative Commons licence
// counts as an Adaptation (CC 3.0 §1(a), "synching"). So NoDerivs tracks (ND) can never be used
// and ShareAlike tracks (SA) would force the user's video under CC BY-SA: neither is returned.
// NonCommercial tracks (NC) only with `noncommercial: true`, for videos that earn nothing.
// Openverse is asked for those licences only and each track's licence URL is checked again.
//
// `download` is the MP3 on Jamendo's storage that the app fetches. Replies are cached in
// `jamendo_cache`: fresh rows answer without calling Openverse (anonymous use is limited to
// 100 calls a minute and 1000 a day), a stale row is served when Openverse refuses or is down.
// With OPENVERSE_CLIENT_ID and OPENVERSE_CLIENT_SECRET set (a registered Openverse app), calls
// carry its access token for the registered app's higher limits; without them, or when the
// token cannot be had, they are anonymous.
import { serve } from "https://deno.land/std@0.190.0/http/server.ts";
import { createClient } from "https://esm.sh/@supabase/supabase-js@2.57.2";

const cors = { "Access-Control-Allow-Origin": "*", "Access-Control-Allow-Headers": "authorization, x-client-info, apikey, content-type" };
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { ...cors, "Content-Type": "application/json" } });
const API = "https://api.openverse.org/v1/audio/";
// the top 5 of a search a page
const PER_PAGE = 5;
// Search replies younger than this are served from the cache.
const TTL_MS = 6 * 60 * 60 * 1000;
// Rows not refreshed for this long are deleted.
const PRUNE_MS = 7 * 24 * 60 * 60 * 1000;
const UA = "Bastet Studio (music search)";

// The registered app's access token, kept while this instance lives and renewed a minute
// before it expires. null: no app configured, or Openverse would not give a token.
let token: { value: string; until: number } | null = null;
let tokenRetryAt = 0;
async function accessToken(): Promise<string | null> {
  const id = Deno.env.get("OPENVERSE_CLIENT_ID");
  const secret = Deno.env.get("OPENVERSE_CLIENT_SECRET");
  if (!id || !secret) return null;
  if (token && Date.now() < token.until) return token.value;
  if (Date.now() < tokenRetryAt) return null;
  try {
    const r = await fetch("https://api.openverse.org/v1/auth_tokens/token/", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", "User-Agent": UA },
      body: new URLSearchParams({ client_id: id, client_secret: secret, grant_type: "client_credentials" }),
    });
    const b = r.ok ? await r.json().catch(() => null) : null;
    if (typeof b?.access_token === "string") {
      token = { value: b.access_token, until: Date.now() + Math.max(60, (Number(b.expires_in) || 3600) - 60) * 1000 };
      return token.value;
    }
    console.warn(`openverse token: HTTP ${r.status}`);
  } catch (e) {
    console.warn(`openverse token: ${e}`);
  }
  // searches go on anonymously; ask again in five minutes
  token = null;
  tokenRetryAt = Date.now() + 5 * 60 * 1000;
  return null;
}

// The licence part of a Creative Commons URL ("by", "by-nc" …), whatever its version or port.
const ccKind = (url: unknown) => (typeof url === "string" ? /creativecommons\.org\/licenses\/([a-z-]+)\//.exec(url)?.[1] : undefined);
const usable = (url: unknown, nc: boolean) => {
  const kind = ccKind(url);
  return kind === "by" || (nc && kind === "by-nc");
};

// Jamendo's track id from the MP3 link (`…storage.jamendo.com/?trackid=20237&format=mp32`) or the
// track page (`www.jamendo.com/track/20237`).
const trackId = (t: { url?: string; foreign_landing_url?: string }) =>
  /[?&]trackid=(\d+)/.exec(t.url ?? "")?.[1] ?? /jamendo\.com\/track\/(\d+)/.exec(t.foreign_landing_url ?? "")?.[1];
// The album cover on Jamendo (the app shows covers from Jamendo only).
const cover = (albumPage: unknown) => {
  const id = typeof albumPage === "string" ? /jamendo\.com\/album\/(\d+)/.exec(albumPage)?.[1] : undefined;
  return id ? `https://usercontent.jamendo.com?type=album&id=${id}&width=100` : null;
};
const isJamendo = (u: unknown) => {
  try {
    const url = new URL(String(u));
    return url.protocol === "https:" && (url.hostname === "jamendo.com" || url.hostname.endsWith(".jamendo.com"));
  } catch {
    return false;
  }
};

// deno-lint-ignore no-explicit-any
const track = (t: any) => {
  const id = trackId(t);
  if (!id || !isJamendo(t.url) || !usable(t.license_url, true)) return null;
  return {
    id,
    name: t.title ?? "",
    artist: t.creator ?? "",
    duration: Math.round((Number(t.duration) || 0) / 1000),
    image: cover(t.audio_set?.foreign_landing_url),
    download: `https://prod-1.storage.jamendo.com/?trackid=${id}&format=mp32`,
    licenseUrl: t.license_url,
    shareUrl: t.foreign_landing_url || `https://www.jamendo.com/track/${id}`,
  };
};

serve(async (req) => {
  if (req.method === "OPTIONS") return new Response(null, { headers: cors });
  const { query, page, noncommercial } = await req.json().catch(() => ({}));

  const p = Math.max(1, Math.min(50, Number(page) || 1));
  // normalised so "Lo  Fi" and "lo fi" share a row
  const q = typeof query === "string" ? query.trim().toLowerCase().replace(/\s+/g, " ").slice(0, 100) : "";
  const nc = noncommercial === true;
  // "ov5|": rows written from Openverse, 5 a page (older rows came from Jamendo's API or had 20)
  const cacheKey = `ov5|${q}|${p}|${nc ? "by,by-nc" : "by"}`;
  const db = createClient(Deno.env.get("SUPABASE_URL") ?? "", Deno.env.get("SUPABASE_SERVICE_ROLE_KEY") ?? "", { auth: { persistSession: false } });
  const { data: cached } = await db.from("jamendo_cache").select("body, fetched_at").eq("key", cacheKey).maybeSingle();
  if (cached && Date.now() - new Date(cached.fetched_at).getTime() < TTL_MS) return json({ ...cached.body, cached: true });

  const params = new URLSearchParams({
    source: "jamendo",
    category: "music",
    license: nc ? "by,by-nc" : "by",
    page_size: String(PER_PAGE),
    page: String(p),
  });
  if (q) params.set("q", q);
  let r: Response | null = null;
  // deno-lint-ignore no-explicit-any
  let body: any = null;
  try {
    const bearer = await accessToken();
    r = await fetch(`${API}?${params}`, { headers: { "User-Agent": UA, ...(bearer ? { Authorization: `Bearer ${bearer}` } : {}) } });
    body = await r.json().catch(() => null);
    // 401 also means a page past the 240 results Openverse gives ("pagination depth"), which
    // says nothing about the token
    if (r.status === 401 && bearer && !/pagination depth/i.test(String(body?.detail))) {
      // the token was refused (expired or revoked): drop it and ask anonymously
      token = null;
      r = await fetch(`${API}?${params}`, { headers: { "User-Agent": UA } });
      body = await r.json().catch(() => null);
    }
    if (!r.ok) body = null;
  } catch (e) {
    console.warn(`openverse: ${e}`);
  }
  if (!body || !Array.isArray(body.results)) {
    // rate limited or down: an old answer beats none
    if (cached) return json({ ...cached.body, cached: true, stale: true });
    // a page past the last one: Openverse answers 400, or 401 past the 240 results it gives
    // anonymous callers
    if (p > 1 && (r?.status === 400 || r?.status === 401)) return json({ results: [], totalPages: p - 1 });
    console.warn(`openverse: HTTP ${r?.status} for "${cacheKey}"`);
    return json({ error: body?.detail || `music search returned ${r?.status ?? "no answer"}` }, 502);
  }
  const results = [];
  const seen = new Set<string>();
  for (const raw of body.results) {
    const t = track(raw);
    if (!t || seen.has(t.id) || !usable(t.licenseUrl, nc)) continue;
    seen.add(t.id);
    results.push(t);
  }
  const totalPages = Math.max(p, Math.min(50, Number(body.page_count) || p));
  const reply = { results, totalPages };
  await db.from("jamendo_cache").upsert({ key: cacheKey, body: reply, fetched_at: new Date().toISOString() });
  await db.from("jamendo_cache").delete().lt("fetched_at", new Date(Date.now() - PRUNE_MS).toISOString());
  return json(reply);
});
