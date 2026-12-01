// screenforge.studio/share-sitemap.xml: the sitemap index of the share links (robots.txt points
// here). It lists one sitemap per 1,000 links (share-sitemap/<n>.xml), so 100,000 links are
// 100 small files instead of one file past the 50,000-URL / 50 MB limit of a sitemap.
import { cachedXml, ORIGIN, share, xml } from "./_share-sitemap.js";

// an index has at most 50,000 sitemaps (50 million links)
const MAX_SITEMAPS = 50000;

export function onRequestGet({ request, waitUntil }) {
  return cachedXml(request, waitUntil, 3600, async () => {
    const { total, size } = await share({ action: "sitemap_count" });
    const pages = Math.min(MAX_SITEMAPS, Math.max(1, Math.ceil(Number(total) / Number(size))));
    const items = Array.from({ length: pages }, (_, i) => `<sitemap><loc>${xml(`${ORIGIN}/share-sitemap/${i + 1}.xml`)}</loc></sitemap>`);
    return `<?xml version="1.0" encoding="UTF-8"?>\n<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${items.join("\n")}\n</sitemapindex>\n`;
  });
}
