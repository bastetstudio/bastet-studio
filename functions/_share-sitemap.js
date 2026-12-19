// What the share-link sitemap files share: the `share` Supabase function and the XML bits.
// share-sitemap.xml.js is the sitemap index, share-sitemap/[n].js one page of 1,000 links.

const SUPABASE_URL = "https://kxpppjdcqkxpybdawxum.supabase.co";
// the public anon key: site.yml / deploy-site.sh fill in the placeholder at deploy time
const SUPABASE_ANON_KEY = "__SUPABASE_ANON_KEY__";
export const HSTS = "max-age=31536000; includeSubDomains";
export const ORIGIN = "https://screenforge.studio";

export async function share(body) {
  const r = await fetch(`${SUPABASE_URL}/functions/v1/share`, {
    method: "POST",
    headers: { apikey: SUPABASE_ANON_KEY, Authorization: `Bearer ${SUPABASE_ANON_KEY}`, "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!r.ok) throw new Error(String(r.status));
  return r.json();
}

export const xml = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&apos;" })[c]);
// characters XML 1.0 does not allow, which a pasted description may carry
export const clean = (s) => String(s ?? "").replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F￾￿]/g, "");
export const iso = (t) => { const d = new Date(t); return isNaN(d) ? "" : d.toISOString(); };

// A sitemap file from the edge cache, or made and kept there for `ttl` seconds. A failure is
// never cached: crawlers retry a 503 later.
export async function cachedXml(request, waitUntil, ttl, make) {
  const key = new Request(new URL(new URL(request.url).pathname, request.url).toString());
  const cached = await caches.default.match(key);
  if (cached) return cached;
  let body;
  try {
    body = await make();
  } catch {
    return new Response("The sitemap could not be loaded. Try again in a moment.", { status: 503, headers: { "strict-transport-security": HSTS, "retry-after": "600" } });
  }
  if (body == null) return new Response("No such sitemap page.", { status: 404, headers: { "strict-transport-security": HSTS } });
  const res = new Response(body, { headers: { "strict-transport-security": HSTS, "content-type": "application/xml; charset=utf-8", "cache-control": `public, max-age=${ttl}` } });
  waitUntil(caches.default.put(key, res.clone()));
  return res;
}
