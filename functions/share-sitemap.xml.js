// screenforge.studio/share-sitemap.xml: every share link as a Google video sitemap, so search
// engines find the share pages (functions/s/[id].js), which nothing else links to. The list
// comes from the `share` Supabase function's `sitemap` action; robots.txt points here.

const SUPABASE_URL = "https://kxpppjdcqkxpybdawxum.supabase.co";
// the public anon key (as in functions/s/[id].js)
const SUPABASE_ANON_KEY = "__SUPABASE_ANON_KEY__";
const HSTS = "max-age=31536000; includeSubDomains";
// crawlers read it a few times a day at most: kept in the edge cache for an hour
const TTL = 3600;

const xml = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&apos;" })[c]);
// characters XML 1.0 does not allow, which a pasted description may carry
const clean = (s) => String(s ?? "").replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F￾￿]/g, "");
const iso = (t) => { const d = new Date(t); return isNaN(d) ? "" : d.toISOString(); };

function entry(l) {
  const lastmod = iso(l.updated_at);
  const head = `<loc>${xml(l.url)}</loc>${lastmod ? `<lastmod>${lastmod}</lastmod>` : ""}`;
  // a video entry needs a thumbnail; a link without a poster is listed as a plain page
  if (!l.poster) return `<url>${head}</url>`;
  const title = clean(l.title || "Screen recording").slice(0, 100);
  const description = clean(l.description || `${title}, recorded and shared with ScreenForge.`).slice(0, 2048);
  const secs = Math.round(Number(l.duration_ms) / 1000);
  const published = iso(l.created_at);
  const tags = (Array.isArray(l.tags) ? l.tags : []).filter((t) => typeof t === "string" && t).slice(0, 32);
  return `<url>${head}<video:video>`
    + `<video:thumbnail_loc>${xml(l.poster)}</video:thumbnail_loc>`
    + `<video:title>${xml(title)}</video:title>`
    + `<video:description>${xml(description)}</video:description>`
    + `<video:content_loc>${xml(l.video)}</video:content_loc>`
    + (secs >= 1 && secs <= 28800 ? `<video:duration>${secs}</video:duration>` : "")
    + (published ? `<video:publication_date>${published}</video:publication_date>` : "")
    + (Number.isFinite(Number(l.views)) ? `<video:view_count>${Number(l.views)}</video:view_count>` : "")
    + `<video:family_friendly>yes</video:family_friendly>`
    + tags.map((t) => `<video:tag>${xml(clean(t))}</video:tag>`).join("")
    + `</video:video></url>`;
}

export async function onRequestGet({ request, waitUntil }) {
  const key = new Request(new URL("/share-sitemap.xml", request.url).toString());
  const cached = await caches.default.match(key);
  if (cached) return cached;
  let links;
  try {
    const r = await fetch(`${SUPABASE_URL}/functions/v1/share`, {
      method: "POST",
      headers: { apikey: SUPABASE_ANON_KEY, Authorization: `Bearer ${SUPABASE_ANON_KEY}`, "Content-Type": "application/json" },
      body: JSON.stringify({ action: "sitemap" }),
    });
    if (!r.ok) throw new Error(String(r.status));
    links = (await r.json()).links;
    if (!Array.isArray(links)) throw new Error("no links");
  } catch {
    // never cache a failure: crawlers retry a 503 later
    return new Response("The sitemap could not be loaded. Try again in a moment.", { status: 503, headers: { "strict-transport-security": HSTS, "retry-after": "600" } });
  }
  const body = `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:video="http://www.google.com/schemas/sitemap-video/1.1">\n${links.map(entry).join("\n")}\n</urlset>\n`;
  const res = new Response(body, { headers: { "strict-transport-security": HSTS, "content-type": "application/xml; charset=utf-8", "cache-control": `public, max-age=${TTL}` } });
  waitUntil(caches.default.put(key, res.clone()));
  return res;
}
