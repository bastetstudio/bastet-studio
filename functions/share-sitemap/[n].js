// screenforge.studio/share-sitemap/<n>.xml: page n (from 1) of the share links, oldest first, as a
// Google video sitemap; share-sitemap.xml lists the pages. A page keeps its links as new ones
// are added (they go on the last page), so a page is cached for hours.
import { cachedXml, clean, iso, share, xml } from "../_share-sitemap.js";

function entry(l) {
  const lastmod = iso(l.updated_at);
  const head = `<loc>${xml(l.url)}</loc>${lastmod ? `<lastmod>${lastmod}</lastmod>` : ""}`;
  // a video entry needs a thumbnail; a link without a poster is listed as a plain page
  if (!l.poster) return `<url>${head}</url>`;
  const title = clean(l.title || "Screen recording").slice(0, 100);
  const description = clean(l.description || `${title}, recorded and shared with Bastet Studio.`).slice(0, 2048);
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

export function onRequestGet({ params, request, waitUntil }) {
  const m = String(params.n ?? "").match(/^([1-9]\d{0,4})\.xml$/);
  return cachedXml(request, waitUntil, 6 * 3600, async () => {
    if (!m) return null;
    const { links } = await share({ action: "sitemap", page: Number(m[1]) });
    if (!Array.isArray(links)) throw new Error("no links");
    // past the last page: a 404, except page 1, which is an empty sitemap while there are no links
    if (!links.length && m[1] !== "1") return null;
    return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:video="http://www.google.com/schemas/sitemap-video/1.1">\n${links.map(entry).join("\n")}\n</urlset>\n`;
  });
}
