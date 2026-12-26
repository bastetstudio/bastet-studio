// bastet.studio/s/<id>: the page a Bastet Studio share link opens (Cloudflare Pages Function;
// `wrangler pages deploy site` picks up this functions/ folder from the repo root). It asks the
// `share` Supabase function for the link and renders the player server side, so Slack, X,
// iMessage and others unfurl the link with its title and poster. The video itself is served
// from the R2 bucket's public domain (media.screenforge.studio).

const SUPABASE_URL = "https://kxpppjdcqkxpybdawxum.supabase.co";
// the public anon key, filled in at deploy time (scripts/site-anon-key.sh); the share function only answers `get` and
// `view` without a device-bound license key
const SUPABASE_ANON_KEY = "__SUPABASE_ANON_KEY__";

// _headers does not apply to Pages Function responses, so the share page sets HSTS itself
const HSTS = "max-age=31536000; includeSubDomains";

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

function duration(ms) {
  if (!ms) return "";
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

// A chapter line of a description: `00:00 Intro`, `1:02:03 Wrap-up`.
const CHAPTER = /^((?:\d{1,2}:)?\d{1,2}:\d{2})\s+(.+)$/;
const seconds = (t) => t.split(":").reduce((n, p) => n * 60 + Number(p), 0);

// A credit line the app adds to a description: `Music: "Lights" by Ann (…)`, `Photo by Ann (…) on Unsplash (…)`.
const CREDIT = /^(?:music|song|track|sound|audio|photo|image|picture|video|footage|icon|font)s?(?::|\s+by\b)/i;
const isCredit = (l) => CREDIT.test(l.trim());

// A description split into what it says and its credit lines (shown apart, small, at the end).
function split(text) {
  const lines = String(text ?? "").split("\n");
  return { body: lines.filter((l) => !isCredit(l)).join("\n"), credits: lines.map((l) => l.trim()).filter(isCredit) };
}

const link = (url, label) => `<a href="${esc(url)}" rel="nofollow ugc noopener" target="_blank">${esc(label)}</a>`;
// what a bare link shows: the address without its scheme, www and query
const short = (url) => url.replace(/^https?:\/\/(www\.)?/, "").replace(/[?#].*$/, "").replace(/\/$/, "");

// A line of plain text as HTML with its addresses as links. `Name (https://…)`, the way the app
// writes credits, links the name: the words back to the last ": ", " by ", " on ", " under " or
// ", " (`Photo by Ann (…) on Unsplash (…)` → Ann and Unsplash). A bare address shows short.
function linkify(line) {
  const re = /\s?\((https?:\/\/[^\s()]+)\)|https?:\/\/[^\s<>"]*[^\s<>".,;:!?)\]']/g;
  let out = "", last = 0;
  for (const m of line.matchAll(re)) {
    const before = line.slice(last, m.index);
    if (m[1]) {
      const cut = Math.max(0, ...[": ", " by ", " on ", " under ", ", ", " · ", " - "].map((d) => { const i = before.lastIndexOf(d); return i < 0 ? 0 : i + d.length; }));
      const name = before.slice(cut);
      out += name.trim() ? esc(before.slice(0, cut)) + link(m[1], name) : esc(before) + " " + link(m[1], short(m[1]));
    } else {
      out += esc(before) + link(m[0], short(m[0]));
    }
    last = m.index + m[0].length;
  }
  return out + esc(line.slice(last));
}

// The description as HTML: paragraphs, and chapter lines as times that jump the player there.
function describe(text) {
  const blocks = String(text ?? "").trim().split(/\n\s*\n/).filter((b) => b.trim());
  return blocks.map((block) => {
    const lines = block.split("\n").map((l) => l.trim()).filter(Boolean);
    const chapters = lines.filter((l) => CHAPTER.test(l));
    if (chapters.length >= 2 && chapters.length >= lines.length - 1) {
      const head = lines.length > chapters.length ? `<h2>${esc(lines.find((l) => !CHAPTER.test(l)))}</h2>` : "";
      const items = chapters.map((l) => { const [, t, name] = l.match(CHAPTER); return `<li><a href="#t=${seconds(t)}" data-t="${seconds(t)}">${esc(t)}</a><span>${esc(name)}</span></li>`; }).join("");
      return `${head}<ol class="chapters">${items}</ol>`;
    }
    return `<p>${lines.map(linkify).join("<br>")}</p>`;
  }).join("");
}

// ISO 8601 duration for structured data: 107000 ms → PT1M47S.
function isoDuration(ms) {
  const t = Math.max(1, Math.round(ms / 1000));
  const h = Math.floor(t / 3600), m = Math.floor((t % 3600) / 60), s = t % 60;
  return `PT${h ? `${h}H` : ""}${m ? `${m}M` : ""}${s ? `${s}S` : ""}`;
}

// JSON inside <script type="application/ld+json">: nothing in it may close the tag.
const ldJson = (o) => JSON.stringify(o).replace(/</g, "\\u003c");

// The description's opening, for link previews (no chapter list).
function summary(text) {
  const prose = split(text).body.split("\n").map((l) => l.trim()).filter((l) => l && !CHAPTER.test(l) && l !== "Chapters").join(" ");
  return prose.length > 200 ? prose.slice(0, 197).replace(/\s+\S*$/, "") + "…" : prose;
}

const STYLE = `
:root{--ground:#15161e;--ink:#1e1f29;--line:rgba(248,248,242,.10);--fg:#c9cbdc;--white:#f8f8f2;--dim:#8e90a6;--accent:#ff8a5c;--on-accent:#1e1f29;color-scheme:dark}
:root[data-theme="light"]{--ground:#ececf1;--ink:#f6f6fa;--line:rgba(30,31,41,.12);--fg:#2e2f3b;--white:#1a1b24;--dim:#5f6175;--accent:#d4442a;--on-accent:#fff;color-scheme:light}
*{margin:0;padding:0;box-sizing:border-box}
body{background:var(--ground);color:var(--fg);font:15px/1.5 Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;min-height:100vh;display:flex;flex-direction:column}
header,main,footer{width:100%;max-width:1100px;margin:0 auto;padding:0 16px}
header{display:flex;align-items:center;justify-content:space-between;height:60px}
.brand{display:flex;align-items:center;gap:8px;color:var(--white);text-decoration:none;font-weight:600}
.brand img{width:22px;height:22px}
.wordmark{display:inline-flex}.wordmark svg{display:block;height:.78em;width:auto}.wm-a{stroke:var(--accent)}
.btn{display:inline-flex;align-items:center;height:34px;padding:0 14px;border-radius:2px;border:1px solid var(--line);background:var(--ink);color:var(--white);font:inherit;font-size:13.5px;cursor:pointer;text-decoration:none}
.btn.accent{background:var(--accent);border-color:var(--accent);color:var(--on-accent);font-weight:600}
.player{background:#000;border-radius:10px;overflow:hidden;border:1px solid var(--line)}
video{display:block;width:100%;max-height:78vh;background:#000}
h1{color:var(--white);font-size:22px;font-weight:600;letter-spacing:-.01em;margin:18px 0 4px;overflow-wrap:anywhere}
.meta{color:var(--dim);font-size:13.5px;display:flex;gap:14px;flex-wrap:wrap;align-items:center}
.row{display:flex;justify-content:space-between;align-items:flex-start;gap:16px;flex-wrap:wrap}
.actions{display:flex;gap:8px;margin-top:18px}
.about{max-width:760px;margin-top:18px;color:var(--fg);font-size:15px}
.about p{margin-bottom:12px;overflow-wrap:anywhere}
.about h2{color:var(--white);font-size:14px;font-weight:600;margin:6px 0 6px}
.chapters{list-style:none;margin-bottom:12px}
.chapters li{display:flex;gap:12px;padding:3px 0}
.chapters a{color:var(--accent);text-decoration:none;font-variant-numeric:tabular-nums;min-width:52px}
.chapters a:hover{text-decoration:underline}
.tags{display:flex;flex-wrap:wrap;gap:6px;margin-top:4px}
.about a{color:var(--accent);text-decoration:none}
.about a:hover{text-decoration:underline}
.credits{margin-top:18px;padding-top:12px;border-top:1px solid var(--line);color:var(--dim);font-size:12.5px;line-height:1.7}
.credits h2{color:var(--dim);font-size:11px;font-weight:600;letter-spacing:.06em;text-transform:uppercase;margin:0 0 2px}
.credits a{color:var(--fg)}
.tags span{color:var(--dim);font-size:12.5px;border:1px solid var(--line);border-radius:2px;padding:2px 8px}
footer{margin-top:auto;padding-top:40px;padding-bottom:28px;color:var(--dim);font-size:13px;text-align:center}
footer a{color:var(--fg)}
.gone{text-align:center;padding:18vh 0}
.gone h1{font-size:26px}
.btn svg{width:15px;height:15px;margin-right:7px;flex:none}
.qr{display:block;background:#fff;border-radius:2px}
.qr svg{display:block;width:100%;height:100%}
#qr-view{position:fixed;inset:0;z-index:10;display:none;flex-direction:column;align-items:center;justify-content:center;gap:18px;padding:16px;background:rgba(10,10,14,.9);cursor:zoom-out}
#qr-view.open{display:flex}
#qr-view .qr{width:min(72vmin,460px);height:min(72vmin,460px)}
#qr-view p{color:#f8f8f2;font-size:clamp(16px,2.8vmin,24px);text-align:center;overflow-wrap:anywhere}
.top{display:flex;align-items:center;gap:10px}
.mode-toggle{position:relative;display:inline-block;width:56px;height:28px;padding:0;border:1px solid var(--line);background:var(--ink);border-radius:2px;cursor:pointer}
.mode-toggle svg{position:absolute;top:50%;width:14px;height:14px;transform:translateY(-50%);color:var(--dim);z-index:1;transition:color .18s}
.mode-toggle .sun{left:6px}
.mode-toggle .moon{right:6px}
.mode-toggle .knob{position:absolute;top:2px;left:2px;width:22px;height:22px;background:var(--accent);border-radius:2px;transition:transform .18s ease}
.mode-toggle[aria-checked="true"] .knob{transform:translateX(28px)}
.mode-toggle[aria-checked="true"] .moon,.mode-toggle[aria-checked="false"] .sun{color:var(--on-accent)}
.mode-toggle:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
@media (prefers-reduced-motion:reduce){.mode-toggle .knob,.mode-toggle svg{transition:none}}
`;

function page({ title, head = "", body }) {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>${esc(title)}</title><link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="preconnect" href="https://fonts.googleapis.com"><link href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600&display=swap" rel="stylesheet">
${head}<style>${STYLE}</style>
<script>
// the same theme as the rest of bastet.studio: the choice its toggle stored, else light
(function(){var t=null;try{t=localStorage.getItem("theme")}catch(e){}if(t!=="light"&&t!=="dark")t="light";document.documentElement.dataset.theme=t})();
</script></head><body>
<header><a class="brand" href="/?ref=share"><img src="/favicon.svg" alt=""><span class="wordmark"><svg viewBox="0 0 1022 100" role="img" aria-label="Bastet Studio"><g fill="none" stroke-width="16" stroke-miterlimit="6"><g class="wm-a"><path d="M8 48H42A20 20 0 0 0 42 8H8V92H44A22 22 0 0 0 44 48"/><path transform="translate(80 0)" d="M4 100L40 8L76 100"/><path transform="translate(170 0)" d="M62 20C56 11 47 8 36 8C20 8 10 16 10 28C10 42 22 46 36 50C52 54 63 59 63 72C63 85 52 92 36 92C23 92 13 88 7 78"/><path transform="translate(254 0)" d="M0 8H68M34 8V100"/><path transform="translate(338 0)" d="M4 8H60M4 50H60M4 92H60"/><path transform="translate(416 0)" d="M0 8H68M34 8V100"/></g><g stroke="currentColor"><path transform="translate(534 0)" d="M62 20C56 11 47 8 36 8C20 8 10 16 10 28C10 42 22 46 36 50C52 54 63 59 63 72C63 85 52 92 36 92C23 92 13 88 7 78"/><path transform="translate(618 0)" d="M0 8H68M34 8V100"/><path transform="translate(702 0)" d="M8 0V62C8 82 19 92 36 92S64 82 64 62V0"/><path transform="translate(790 0)" d="M8 8H34A42 42 0 0 1 34 92H8Z"/><path transform="translate(886 0)" d="M8 0V100"/><path transform="translate(918 0)" d="M50 8A42 42 0 1 1 49.9 8Z"/></g></g></svg></span></a><div class="top"><button type="button" class="mode-toggle" role="switch" aria-checked="false" aria-label="Light theme" title="Switch to dark"><svg class="sun" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><svg class="moon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z"/></svg><span class="knob"></span></button><a class="btn accent" href="/download.html?ref=share">Try Bastet Studio</a></div></header>
${body}
<footer>Recorded and shared with <a href="/?ref=share">Bastet Studio</a>, the screen recorder with an AI editor.</footer>
<script>
(function(){var root=document.documentElement,sw=document.querySelector(".mode-toggle");if(!sw)return;
function paint(){var dark=root.dataset.theme==="dark";sw.setAttribute("aria-checked",String(dark));sw.setAttribute("aria-label",dark?"Dark theme":"Light theme");sw.title=dark?"Switch to light":"Switch to dark"}
sw.addEventListener("click",function(){var next=root.dataset.theme==="dark"?"light":"dark";root.dataset.theme=next;try{localStorage.setItem("theme",next)}catch(e){}paint()});paint()})();
</script>
</body></html>`;
}

function notFound() {
  const body = `<main class="gone"><h1>This video is not available</h1><p class="meta" style="justify-content:center;margin-top:8px">Its video may not be uploaded yet, or the link was deleted or mistyped.</p></main>`;
  return new Response(page({ title: "Video not available · Bastet Studio", head: `<meta name="robots" content="noindex">`, body }), { status: 404, headers: { "strict-transport-security": HSTS, "content-type": "text/html; charset=utf-8", "cache-control": "public, max-age=30" } });
}

// Pages Functions are not cached by Cloudflare on their own: the rendered page is kept in the
// edge cache for this long, so a visit does not wait on Supabase each time. A replaced video
// (new `rev`) shows within this time.
const PAGE_TTL = 30;

export async function onRequestGet({ params, request, waitUntil }) {
  const id = String(params.id ?? "");
  if (!/^[A-Za-z0-9]{12}$/.test(id)) return notFound();
  const key = new Request(new URL(`/s/${id}`, request.url).toString());
  const cached = await caches.default.match(key);
  if (cached) return cached;
  const res = await render(id);
  if (res.status === 200) waitUntil(caches.default.put(key, res.clone()));
  return res;
}

async function render(id) {
  let s;
  try {
    const r = await fetch(`${SUPABASE_URL}/functions/v1/share`, {
      method: "POST",
      headers: { apikey: SUPABASE_ANON_KEY, Authorization: `Bearer ${SUPABASE_ANON_KEY}`, "Content-Type": "application/json" },
      body: JSON.stringify({ action: "get", id }),
    });
    if (r.status === 404) return notFound();
    if (!r.ok) return new Response("This video could not be loaded. Try again in a moment.", { status: 502, headers: { "strict-transport-security": HSTS } });
    s = await r.json();
    // links made before the rename name the old domain; every page here gives the new one
    s.url = `https://bastet.studio/s/${id}`;
  } catch {
    return new Response("This video could not be loaded. Try again in a moment.", { status: 502, headers: { "strict-transport-security": HSTS } });
  }
  const title = s.title || "Screen recording";
  const about = summary(s.description);
  const { body: prose, credits } = split(s.description);
  const tags = Array.isArray(s.tags) ? s.tags.filter((t) => typeof t === "string" && t) : [];
  const date = s.created_at ? new Date(s.created_at).toLocaleDateString("en-US", { year: "numeric", month: "short", day: "numeric" }) : "";
  const desc = about || `Watch “${title}”${s.duration_ms ? `, a ${duration(s.duration_ms)} video` : ""} recorded and shared with Bastet Studio.`;
  const uploaded = s.created_at ? new Date(s.created_at).toISOString() : "";
  // what Google reads to list the page as a video result (thumbnail, length, date)
  const ld = {
    "@context": "https://schema.org",
    "@type": "VideoObject",
    name: title,
    description: (prose.trim() || desc).slice(0, 2000),
    url: s.url,
    contentUrl: s.video,
    encodingFormat: "video/mp4",
    ...(s.poster ? { thumbnailUrl: [s.poster] } : {}),
    ...(uploaded ? { uploadDate: uploaded } : {}),
    ...(s.duration_ms ? { duration: isoDuration(s.duration_ms) } : {}),
    ...(s.width ? { width: s.width, height: s.height } : {}),
    ...(tags.length ? { keywords: tags.join(", ") } : {}),
    interactionStatistic: { "@type": "InteractionCounter", interactionType: { "@type": "WatchAction" }, userInteractionCount: Number(s.views) || 0 },
    publisher: { "@type": "Organization", name: "Bastet Studio", url: "https://bastet.studio/", logo: { "@type": "ImageObject", url: "https://bastet.studio/favicon-512.png" } },
  };
  const og = [
    `<link rel="canonical" href="${esc(s.url)}">`,
    `<meta name="robots" content="index, follow, max-image-preview:large, max-video-preview:-1">`,
    `<meta property="og:type" content="video.other">`,
    `<meta property="og:site_name" content="Bastet Studio">`,
    `<meta property="og:title" content="${esc(title)}">`,
    `<meta name="description" content="${esc(desc)}"><meta property="og:description" content="${esc(desc)}"><meta name="twitter:description" content="${esc(desc)}">`,
    tags.length ? `<meta name="keywords" content="${esc(tags.join(", "))}">` : "",
    `<meta property="og:url" content="${esc(s.url)}">`,
    `<meta property="og:video" content="${esc(s.video)}">`,
    `<meta property="og:video:secure_url" content="${esc(s.video)}">`,
    `<meta property="og:video:type" content="video/mp4">`,
    s.width ? `<meta property="og:video:width" content="${s.width}"><meta property="og:video:height" content="${s.height}">` : "",
    s.duration_ms ? `<meta property="video:duration" content="${Math.round(s.duration_ms / 1000)}">` : "",
    uploaded ? `<meta property="video:release_date" content="${uploaded}">` : "",
    ...tags.slice(0, 10).map((t) => `<meta property="video:tag" content="${esc(t)}">`),
    s.poster ? `<meta property="og:image" content="${esc(s.poster)}"><meta property="og:image:alt" content="${esc(title)}"><meta name="twitter:image" content="${esc(s.poster)}"><meta name="twitter:image:alt" content="${esc(title)}">` : "",
    s.poster && s.width ? `<meta property="og:image:width" content="${s.width}"><meta property="og:image:height" content="${s.height}">` : "",
    `<meta name="twitter:card" content="${s.poster ? "summary_large_image" : "summary"}">`,
    `<meta name="twitter:title" content="${esc(title)}">`,
    `<script type="application/ld+json">${ldJson(ld)}</script>`,
  ].filter(Boolean).join("\n");
  const aspect = s.width && s.height ? ` style="aspect-ratio:${s.width}/${s.height}"` : "";
  const views = `${s.views + 1} view${s.views + 1 === 1 ? "" : "s"}`;
  const body = `<main>
<div class="player"><video controls playsinline preload="metadata" title="${esc(title)}"${aspect}${s.poster ? ` poster="${esc(s.poster)}"` : ""} src="${esc(s.video)}"></video></div>
<div class="row"><div><h1>${esc(title)}</h1><p class="meta">${[date, duration(s.duration_ms), views].filter(Boolean).map(esc).join("<span>·</span>")}</p></div>
<div class="actions"><button class="btn" id="copy" type="button">Copy link</button><button class="btn" id="qr" type="button" title="Show a QR code to scan"><svg viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="1.5" y="1.5" width="5" height="5"/><rect x="9.5" y="1.5" width="5" height="5"/><rect x="1.5" y="9.5" width="5" height="5"/><path d="M9.5 9.5h2.5v2.5h-2.5zM12.5 12.5h2v2h-2z" fill="currentColor" stroke="none"/></svg>QR code</button><a class="btn" href="${esc(s.video)}" download>Download</a></div></div>
${prose.trim() || tags.length || credits.length ? `<section class="about">${describe(prose)}${tags.length ? `<div class="tags">${tags.map((t) => `<span>${esc(t)}</span>`).join("")}</div>` : ""}${credits.length ? `<div class="credits"><h2>Credits</h2>${credits.map((l) => `<div>${linkify(l)}</div>`).join("")}</div>` : ""}</section>` : ""}
</main>
<div id="qr-view" role="dialog" aria-modal="true" aria-label="QR code for this video"><span class="qr" id="qr-big"></span><p>${esc(String(s.url).replace(/^https?:\/\//, ""))}</p><button class="btn" id="qr-close" type="button">Close</button></div>
<script src="https://cdn.jsdelivr.net/npm/qrcode-generator@1.4.4/qrcode.min.js" integrity="sha384-lQXOAyZwHXE55JFyrOMB7nY2Wv+m5ZWNtJcHrd1rceRQXAYNLak8ukN5TjBTcIwz" crossorigin="anonymous"></script>
<script>
(function(){
  // the link as a QR code (SVG, black on white with its quiet zone), large over the page from
  // the QR code button, for a room to scan off a projector
  var view=document.getElementById("qr-view");
  if(typeof qrcode!=="function"){document.getElementById("qr").style.display="none";return}
  var q=qrcode(0,"M");q.addData(${JSON.stringify(s.url)});q.make();
  var n=q.getModuleCount(),z=4,d="";
  for(var y=0;y<n;y++)for(var x=0;x<n;x++)if(q.isDark(y,x))d+="M"+(x+z)+" "+(y+z)+"h1v1h-1z";
  var svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 '+(n+2*z)+" "+(n+2*z)+'" shape-rendering="crispEdges" role="img" aria-label="QR code"><path fill="#000" d="'+d+'"/></svg>';
  document.getElementById("qr-big").innerHTML=svg;
  function open(){view.classList.add("open")}function close(){view.classList.remove("open")}
  document.getElementById("qr").onclick=open;
  view.onclick=close;document.addEventListener("keydown",function(e){if(e.key==="Escape")close()});
})();
// chapter times jump the player (and #t=… in the address starts there)
(function(){var v=document.querySelector("video");if(!v)return;function go(t){v.currentTime=t;v.play().catch(function(){});v.scrollIntoView({behavior:"smooth",block:"center"})}
document.querySelectorAll(".chapters a").forEach(function(a){a.onclick=function(e){e.preventDefault();go(Number(a.dataset.t));history.replaceState(null,"","#t="+a.dataset.t)}});
var m=location.hash.match(/^#t=(\\d+)$/);if(m)v.addEventListener("loadedmetadata",function(){v.currentTime=Number(m[1])},{once:true})})();
// on a phone, full screen turns the video sideways like YouTube does: lock the screen to the
// video's orientation while it is full screen (Android Chrome and others with the Screen
// Orientation API; iOS rotates its own full-screen player with the device)
(function(){var v=document.querySelector("video");var o=screen.orientation;if(!v||!o||typeof o.lock!=="function")return;
function fs(){return document.fullscreenElement||document.webkitFullscreenElement}
function change(){if(fs()){var w=v.videoWidth||${Number(s.width) || 16},h=v.videoHeight||${Number(s.height) || 9};o.lock(w>=h?"landscape":"portrait").catch(function(){})}else{try{o.unlock()}catch(e){}}}
document.addEventListener("fullscreenchange",change);document.addEventListener("webkitfullscreenchange",change)})();
document.getElementById("copy").onclick=function(){var b=this;navigator.clipboard.writeText(${JSON.stringify(s.url)}).then(function(){b.textContent="Copied";setTimeout(function(){b.textContent="Copy link"},1500)})};
try{fetch(${JSON.stringify(`${SUPABASE_URL}/functions/v1/share`)},{method:"POST",keepalive:true,headers:{apikey:${JSON.stringify(SUPABASE_ANON_KEY)},Authorization:"Bearer "+${JSON.stringify(SUPABASE_ANON_KEY)},"Content-Type":"application/json"},body:JSON.stringify({action:"view",id:${JSON.stringify(id)}})})}catch(e){}
</script>`;
  return new Response(page({ title: `${title} · Bastet Studio`, head: og, body }), {
    headers: { "strict-transport-security": HSTS, "content-type": "text/html; charset=utf-8", "cache-control": `public, max-age=${PAGE_TTL}` },
  });
}
