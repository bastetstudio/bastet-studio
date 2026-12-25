// The release email as a Resend Template (alias `release-announcement`). This is the copy the
// function installs (`{ action: "install_template" }`); after that it can be changed in Resend's
// dashboard (Templates), and the next install overwrites it with this one again.
//
// Resend's variables are plain strings (no lists or conditionals), so the changes come as six
// slots, CHANGE_1 … CHANGE_6, each in a <div> of its own: an empty slot is an empty <div>,
// which takes no room. No variable carries HTML.
export const ALIAS = "release-announcement";
export const SLOTS = 6;

export const VARIABLES = [
  { key: "VERSION", type: "string", fallback_value: "" },
  ...Array.from({ length: SLOTS }, (_, i) => ({ key: `CHANGE_${i + 1}`, type: "string", fallback_value: "" })),
  // "…and 5 more" / "" under the list
  { key: "MORE", type: "string", fallback_value: "" },
  { key: "CHANGELOG_URL", type: "string", fallback_value: "https://screenforge.studio/changelog/" },
  { key: "DOWNLOAD_URL", type: "string", fallback_value: "https://screenforge.studio/download" },
  { key: "OPTOUT_URL", type: "string", fallback_value: "https://screenforge.studio/contact" },
];

const change = (n: number) =>
  `<div style="margin:0;padding:0 0 0 18px;text-indent:-18px;font-size:15px;line-height:24px;color:#1d1d1f">{{{CHANGE_${n}}}}</div>`;

export const HTML = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light">
<title>Bastet Studio {{{VERSION}}} is out</title>
</head>
<body style="margin:0;padding:0;background:#f4f4f6;-webkit-font-smoothing:antialiased">
<div style="display:none;max-height:0;overflow:hidden">What's new in Bastet Studio {{{VERSION}}}.</div>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#f4f4f6">
<tr><td align="center" style="padding:32px 16px">
  <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:560px;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif">
    <tr><td style="padding:0 4px 16px">
      <a href="https://screenforge.studio" style="text-decoration:none;color:#1d1d1f;font-size:16px;font-weight:600">
        <img src="https://screenforge.studio/icon.png" width="28" height="28" alt="" style="vertical-align:middle;border:0;border-radius:6px;margin-right:8px">Bastet Studio
      </a>
    </td></tr>
    <tr><td style="background:#ffffff;border-radius:10px;padding:32px 32px 28px">
      <div style="font-size:13px;font-weight:600;letter-spacing:.04em;text-transform:uppercase;color:#e8622c;margin:0 0 8px">New version</div>
      <h1 style="margin:0 0 20px;font-size:24px;line-height:30px;font-weight:700;color:#1d1d1f">Bastet Studio {{{VERSION}}} is out</h1>
      <div style="font-size:15px;line-height:24px;color:#1d1d1f;margin:0 0 8px;font-weight:600">What's new</div>
      ${Array.from({ length: SLOTS }, (_, i) => change(i + 1)).join("\n      ")}
      <div style="margin:6px 0 0;font-size:14px;line-height:22px;color:#6e6e73">{{{MORE}}}</div>
      <table role="presentation" cellpadding="0" cellspacing="0" border="0" style="margin:28px 0 8px">
        <tr>
          <td style="border-radius:2px;background:#e8622c">
            <a href="{{{DOWNLOAD_URL}}}" style="display:inline-block;padding:12px 22px;font-size:15px;font-weight:600;color:#ffffff;text-decoration:none;border-radius:2px">Download {{{VERSION}}}</a>
          </td>
          <td style="padding-left:16px">
            <a href="{{{CHANGELOG_URL}}}" style="font-size:15px;color:#e8622c;text-decoration:none;font-weight:600">Read the changelog →</a>
          </td>
        </tr>
      </table>
      <p style="margin:16px 0 0;font-size:14px;line-height:22px;color:#6e6e73">Bastet Studio also tells you about the update the next time you open it.</p>
    </td></tr>
    <tr><td style="padding:20px 8px 0;font-size:12px;line-height:18px;color:#86868b;text-align:center">
      You get this because you have a Bastet Studio license.<br>
      <a href="{{{OPTOUT_URL}}}" style="color:#86868b;text-decoration:underline">No more update emails</a> · <a href="https://screenforge.studio" style="color:#86868b;text-decoration:underline">screenforge.studio</a>
    </td></tr>
  </table>
</td></tr>
</table>
</body>
</html>`;

export const TEXT = `Bastet Studio {{{VERSION}}} is out

What's new:
{{{CHANGE_1}}}
{{{CHANGE_2}}}
{{{CHANGE_3}}}
{{{CHANGE_4}}}
{{{CHANGE_5}}}
{{{CHANGE_6}}}
{{{MORE}}}

Download: {{{DOWNLOAD_URL}}}
Changelog: {{{CHANGELOG_URL}}}

Bastet Studio also tells you about the update the next time you open it.

--
You get this because you have a Bastet Studio license. No more update emails: {{{OPTOUT_URL}}}
`;
