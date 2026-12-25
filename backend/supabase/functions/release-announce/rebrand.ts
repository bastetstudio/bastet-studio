// The one-time email that ScreenForge is now Bastet Studio, as a Resend Template (alias
// `rebrand-bastet-studio`). Sent once to license holders, after bastet.studio is live.
export const ALIAS = "rebrand-bastet-studio";
/// Its row in `release_announcements`, which is what makes it one-time.
export const CLAIM = "rebrand-bastet";
export const SUBJECT = "ScreenForge is now Bastet Studio";
// the address people know, on the domain already set up for sending
export const FROM = '"Bastet Studio (formerly ScreenForge)" <license@screenforge.studio>';
export const NEW_SITE = "https://bastet.studio";
export const OLD_SITE = "https://screenforge.studio";

export const VARIABLES = [{ key: "OPTOUT_URL", type: "string", fallback_value: `${NEW_SITE}/contact` }];

const p = (html: string) => `<p style="margin:0 0 16px;font-size:15px;line-height:24px;color:#1d1d1f">${html}</p>`;

const h = (text: string) => `<h2 style="margin:24px 0 8px;font-size:17px;line-height:24px;font-weight:700;color:#1d1d1f">${text}</h2>`;

export const HTML = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light">
<title>${SUBJECT}</title>
</head>
<body style="margin:0;padding:0;background:#f4f4f6;-webkit-font-smoothing:antialiased">
<div style="display:none;max-height:0;overflow:hidden">The story behind the new name. Your license keeps working.</div>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#f4f4f6">
<tr><td align="center" style="padding:32px 16px">
  <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:560px;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif">
    <tr><td style="padding:0 4px 16px">
      <a href="${NEW_SITE}" style="text-decoration:none;color:#1d1d1f;font-size:16px;font-weight:600">
        <img src="${NEW_SITE}/icon.png" width="28" height="28" alt="" style="vertical-align:middle;border:0;border-radius:6px;margin-right:8px"><span style="color:#d4442a">Bastet</span> Studio
      </a>
    </td></tr>
    <tr><td style="background:#ffffff;border-radius:10px;padding:32px 32px 20px">
      <h1 style="margin:0 0 20px;font-size:24px;line-height:30px;font-weight:700;color:#1d1d1f">${SUBJECT}</h1>
      ${p("Hi,")}
      ${p("ScreenForge has a new name: <strong>Bastet Studio</strong>.")}
      ${p("The old name was a common one, and another product had one very like it. We wanted a name that people would remember and that was ours.")}
      ${h("Why Bastet?")}
      ${p("Bastet (say <em>BAS-tet</em>) is the cat goddess of ancient Egypt, a daughter of the sun god Ra and a protector of the home. Cats watch everything, quietly, and move only when it matters. That is what we want from a screen recorder: it sees every detail, stays out of your way, and brings the important moment into focus.")}
      ${p("The new icon is her profile and her necklace, drawn in two lines, in the same warm orange you already know.")}
      ${h("What changes for you")}
      ${p("<strong>You don't need to do anything.</strong> Your license, email, projects and share links all keep working. Your app will offer the update as usual, and you'll see the new name and icon after that.")}
      ${p(`Our new home is <a href="${NEW_SITE}" style="color:#d4442a;font-weight:600;text-decoration:none">bastet.studio</a>. The old address will take you there.`)}
      ${p("Questions? Just reply to this email.")}
      ${p("The Bastet Studio team")}
    </td></tr>
    <tr><td style="padding:20px 8px 0;font-size:12px;line-height:18px;color:#86868b;text-align:center">
      You get this because you have a ScreenForge license, now Bastet Studio.<br>
      <a href="{{{OPTOUT_URL}}}" style="color:#86868b;text-decoration:underline">No more update emails</a>
    </td></tr>
  </table>
</td></tr>
</table>
</body>
</html>`;

export const TEXT = `Hi,

ScreenForge has a new name: Bastet Studio.

The old name was a common one, and another product had one very like it. We wanted a name that people would remember and that was ours.

WHY BASTET?

Bastet (say BAS-tet) is the cat goddess of ancient Egypt, a daughter of the sun god Ra and a protector of the home. Cats watch everything, quietly, and move only when it matters. That is what we want from a screen recorder: it sees every detail, stays out of your way, and brings the important moment into focus.

The new icon is her profile and her necklace, drawn in two lines, in the same warm orange you already know.

WHAT CHANGES FOR YOU

You don't need to do anything. Your license, email, projects and share links all keep working. Your app will offer the update as usual, and you'll see the new name and icon after that.

Our new home is ${NEW_SITE}. The old address will take you there.

Questions? Just reply to this email.

The Bastet Studio team

--
You get this because you have a ScreenForge license, now Bastet Studio. No more update emails: {{{OPTOUT_URL}}}
`;

/// Why the cutover is not done yet, or null once the new site answers and the old one redirects to it.
export async function cutoverMissing(get: typeof fetch = fetch): Promise<string | null> {
  const opts = () => ({ redirect: "manual" as const, signal: AbortSignal.timeout(10_000) });
  try {
    const now = await get(`${NEW_SITE}/`, opts());
    if (now.status !== 200 || !(await now.text()).includes("Bastet")) return `${NEW_SITE} does not show the new site yet`;
    const old = await get(`${OLD_SITE}/`, opts());
    await old.body?.cancel();
    const to = old.headers.get("location") ?? "";
    if (![301, 308].includes(old.status) || !URL.canParse(to) || new URL(to).origin !== NEW_SITE) return `${OLD_SITE} does not redirect to ${NEW_SITE} yet`;
    return null;
  } catch (e) {
    return `could not check the new site: ${e instanceof Error ? e.message : e}`;
  }
}
