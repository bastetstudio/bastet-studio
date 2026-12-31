# Bastet Studio license backend (Supabase + Stripe)

Recording and editing are free; export is free as MP4 at 30 fps and up to 1080p, and **the other export options need a license**: a one-time US$49 lifetime key.
(A US$10/month subscription was offered until 14 October 2026 and never sold; `create-checkout` refuses
`plan: "monthly"`, `setup.sh` archives the Stripe price, and `stripe-webhook` would still renew a legacy subscription if one existed.)

Keys are Ed25519-signed tokens the app verifies **offline** against the public key embedded in `crates/sf-license` — the private key only ever lives here as a Supabase
secret, so the public GitHub repo exposes nothing sensitive.

```
 Buy button (app/site) ──▶ create-checkout ──▶ Stripe Checkout
 Stripe ──checkout.session.completed / invoice.paid──▶ stripe-webhook
     └─ sign key (SF_LICENSE_SIGNING_KEY) ─ store in `licenses` ─ email via Resend
 App "Already have a key?" ◀── user pastes the key from the email (verified offline)
 App "Refresh" (expired monthly key) ──▶ license-refresh ──▶ current key for that email
```

## Setup

`backend/setup.sh` performs every step below in one go (payment product and prices, webhook,
Supabase link, schema, functions, secrets; API keys are read from GCP Secret Manager). The
manual steps, for reference:

1. `cargo run -p sf-cli -- license keygen` → put `SF_LICENSE_SIGNING_KEY` in Supabase secrets and
   paste `ISSUER_PUBLIC_KEY_B64` into `crates/sf-license/src/lib.rs`.
2. Stripe: create a product with a one-time US$49 price (`setup.sh` does this; `update-price.sh <cents>` changes the price later, Stripe and Supabase in one go); set `STRIPE_SECRET_KEY`,
   `STRIPE_WEBHOOK_SECRET`, `STRIPE_PRICE_LIFETIME`.
3. Resend: `RESEND_API_KEY`, `LICENSE_FROM_EMAIL`.
4. `supabase db push && supabase functions deploy create-checkout stripe-webhook license-refresh license-activate license-claim export-allowance free-export unsplash jamendo agent voice`
5. Point `PURCHASE_URL` in `crates/sf-license` at your checkout page (or the `create-checkout` URL).

## Activation from the app

The export dialog has no key field. The user enters the email used at checkout and presses
Activate. The app sends `{ email, device }` to `license-activate`, where `device` is a SHA-256 of
the machine's hardware UUID (`sf_license::device_id`; the raw UUID never leaves the machine).

- A license is active on **one computer at a time** (`license_activations`). That computer gets
  its key straight away, signed for it (`device` in the key payload): the app rejects a key bound
  to another computer, or to none, so a copied key file does not export elsewhere, even offline.
- Any other computer: the function emails a 6-digit code to the address on the license and
  returns `{ status: "code_sent" }`. The app asks for the code and sends `{ email, device, code }`;
  the function checks it, **moves the license** to that computer and returns its key.
- The app checks in quietly when the export dialog is created (`send: false`, never emails): a
  computer whose license moved away removes its key; offline, nothing changes.
- Codes are stored hashed (`license_codes`), expire after 15 minutes and allow 5 tries; an email
  gets at most one code a minute and 5 an hour (`license_code_sends`).
- A key is never returned for an email alone, and email lookups are exact: `%` and `_` cannot
  act as wildcards.

The key is verified offline and stored under `~/Library/Application Support/ScreenForge/`.
"Buy" calls `create-checkout` with the email and opens the Stripe URL. The same check-in renews an
expired monthly key. Keys from before device activation (and builds before 0.1.30, which only
trust the embedded public key offline) are not bound to a computer: new builds ask to activate
once; already-activated old builds keep working until updated, since they never ask the server. `license-refresh` only answers activated devices; builds before 0.1.30
that call it with an email alone are asked to update. Set `SUPABASE_URL` in
`crates/sf-license/src/lib.rs` to the project's URL. The anon key is not kept in this public repo:
`crates/sf-license/build.rs` compiles it in from `SF_SUPABASE_ANON_KEY` (a GitHub secret for the
release and site workflows), from `scripts/build-deps.sh` (fetches it with the
Supabase CLI: `supabase login` once, with access to the project) or from `~/Library/Application Support/ScreenForge/supabase-anon-key`
on a developer Mac, and `scripts/site-anon-key.sh` puts it into `site/` and `functions/` at deploy
time in place of `__SUPABASE_ANON_KEY__` (keep JWT verification on the functions: the anon key is
sent as a bearer token).

Export without a license is MP4 at 30 fps and up to 1080p, checked in the app and not counted.
Versions up to v0.1.78 count exports (`export-allowance`, `freeExports` in the catalog), so both
stay for them. Releases up to v0.1.39
allowed three without one and still call `free-export` (`{ device }` when the export dialog opens,
`{ device, record: true }` after an unlicensed export). The function now answers every device with
`{ used: 3 }`, without touching the database, so those versions find their free exports used up
too. Newer versions never call it.

## Unsplash backgrounds

Background → Unsplash searches photos through the `unsplash` function, so the Unsplash access
key stays on the server (`UNSPLASH_ACCESS_KEY`; create an app at unsplash.com/developers).

```
supabase secrets set UNSPLASH_ACCESS_KEY=<access key>
supabase db push
supabase functions deploy unsplash
```

`{ query, page }` returns a page of landscape results (an empty query lists the Wallpapers
topic). When a photo is picked the app sends `{ download: <download_location> }`, which
registers the download with Unsplash as its API guidelines require and returns the image URL;
the app saves the photo in the project's `assets/` (so it renders and exports offline) and
credits the photographer in the sidebar with referral links. Search replies are cached for every user in the
`unsplash_cache` table (migration `20261022000000_unsplash_cache.sql`): a search made in the last
6 hours is answered without calling Unsplash (normalised, so case and spacing do not matter),
a stale reply is served when Unsplash rate-limits or fails, and rows older than 7 days are
pruned. Download tracking is never cached. Until the function is deployed the
tab says the service is not available yet. A demo app on Unsplash allows 50 requests an hour;
apply for production access before release.

## Jamendo music

Audio → Find music on Jamendo searches Creative Commons tracks through the `jamendo` function.
Since late November 2026 Jamendo's own API answers every search, order and licence filter with an
empty "success", so the function searches Jamendo's catalogue on Openverse (api.openverse.org,
`source=jamendo`) instead; the tracks, MP3s, covers and pages are still Jamendo's, and the
request and reply are unchanged, so the app did not change. Openverse needs no key: anonymous
use allows 100 calls a minute, 1000 a day and 240 results (48 pages of 5) a search, which the cache
below keeps well within. A registered Openverse app raises the daily limit to 10,000 (the minute
and 240-result limits stay): register it once (`POST api.openverse.org/v1/auth_tokens/register/`
with a name, description and contact email, then click the link in the email Openverse sends)
and set its credentials as secrets; the function then fetches an access token, renews it before
it expires, and falls back to anonymous calls if it cannot get one. Openverse has no
vocal/instrumental filter, so `instrumental` is not applied, and no popularity order.
`JAMENDO_CLIENT_ID` is no longer used.

```
supabase secrets set OPENVERSE_CLIENT_ID=<client id> OPENVERSE_CLIENT_SECRET=<client secret>
supabase db push
supabase functions deploy jamendo
```

`{ query, page, instrumental }` returns the top 5 tracks a page (an empty query lists tracks without a
search). When a track is picked, the app downloads its MP3 straight from Jamendo's storage into
the project's `assets/` as `jamendo_<id>.mp3` and writes `jamendo_<id>.credit.json` beside it, so
the sidebar can show the artist and licence and copy a credit line for the video description.
Replies are cached in `jamendo_cache` (migration `20261025000000_jamendo_cache.sql`) the same way
as `unsplash_cache` (rows written from Openverse start with `ov5|`); an old reply is served when
Openverse refuses or is down.

Licences. Music set under a video is an Adaptation in every Creative Commons 3.0 licence
(§1(a): synchronising a musical work with a moving image, "synching"). So:

| Track licence | Under a video | Offered |
| --- | --- | --- |
| CC BY | yes, commercial too, with credit | always |
| CC BY-NC | only if the video earns nothing (no ads, sponsors, product promotion) | only with "Include non-commercial music" (never to the agent) |
| CC BY-SA, BY-NC-SA | the video would have to be released under CC BY-SA | never |
| CC BY-ND, BY-NC-ND | not allowed (no Adaptations) | never |
| none given | unknown | never |

The function asks Openverse for `license=by` (`by,by-nc` with `noncommercial`) and checks each
track's licence URL again; the app checks once more before showing a track
and before downloading one. The credit line the app copies names the title, artist, track page
and licence with its link, which is what CC BY asks for.

Jamendo's API terms (devportal.jamendo.com/api_terms_of_use, §3.3, last changed 2013) allow the
API freely for non-commercial uses only; commercial use, "any use that is intended for or
directed toward commercial advantage or any monetary compensation", needs an agreement with
licensing@jamendo.com. Bastet Studio is sold, so get that agreement before release. The same
section says applications must not be designed to cache content or offer offline access, while
the API also flags tracks the app may offer for download (`audiodownload_allowed`); confirm with
Jamendo that saving a chosen track into the user's project is covered. §4.1 asks for the artist
and Jamendo to be credited with a link from each track to its Jamendo page, which every result
row has.

Audio → Import from a link needs no backend: the app downloads the file itself, checks from its
first bytes that it is audio (MP3, M4A, AAC, WAV, OGG, FLAC or AIFF) and saves it in `assets/`.

## Agent (Claude)

The editor's Agent panel edits projects with Claude. The app runs the agent loop and its tools
(`crates/sf-agent`) and sends each Messages API request to the `agent` function as
`{ device, request }`; the function adds the Anthropic key, which only exists as a Supabase
secret, and returns Claude's message unchanged.

```
supabase secrets set ANTHROPIC_API_KEY=<key from the Claude Platform>
supabase db push            # agent_usage table (migration 20261022020000_agent_usage.sql)
supabase functions deploy agent
```

- Only what the agent needs is forwarded: the models the catalog offers (see
  "Models and prices" below; now Claude Opus 5.6, which Auto uses, Claude Sonnet 5.6 and Claude
  Haiku 5.5; a request for a model taken off the menu is answered by the one offered from its family). Credits are charged at each model's list price, so Opus
  uses them twice as fast as Sonnet and Haiku about 20 times slower; its own tools and web
  fetch, limited in the function (no other server tools such as web search), `max_tokens` up to 16,000. Sonnet and Opus requests get
  `fallbacks: "default"`; a reply from a fallback model is priced at that model's rates.
- Each reply's tokens are priced at list price and added to `agent_usage` for the device and
  UTC day. The anon key is public, so spending is capped until agent credits are sold:
  `AGENT_DEVICE_DAILY_USD` per device (default 0.50, then HTTP 402 with a message the app shows)
  and `AGENT_TOTAL_DAILY_USD` for everyone together (default 20); `0` turns a cap off (the
  per-device cap is off in production since 23 October 2026). Device ids are not secret,
  so the per-device cap alone does not stop abuse; the total cap is the backstop.
- The agent is for everyone: each computer gets `AGENT_TRIAL_CREDITS` free credits (default
  50), spent first; Pro adds `AGENT_MONTHLY_CREDITS` a month (default 400, at US$7.99). Packs
  are sold to any email: a computer that is not signed in buys through a claimed checkout and is
  signed in to that email's credits by `license-claim`; an email with credits but no license
  signs in with the emailed code (`license-activate` answers `{ plan: "credits" }`, no key).
  `AGENT_STAFF_EMAILS` (comma separated) lets the team use it with no balance.
- Every build, debug or release, goes through this function: the Anthropic key lives only in
  the `ANTHROPIC_API_KEY` secret here, never in the app.

## Models and prices (the catalog)

The AI models and the prices the app shows are data, not code:

- `functions/_shared/catalog.json` is the base. The functions import it and
  `crates/sf-catalog` compiles it into the app, for a computer that has never been online.
- `catalog_models` and `catalog_settings` (migration `20261221000000_catalog.sql`) are laid over
  it, by model id and by key. **A new model or price is a row there**: no app release and no
  function deploy. The migration's comments have the statements to copy.
- The `catalog` function returns the result. The app asks for it on its splash screen
  and keeps it in `~/Library/Application Support/ScreenForge/screenforge.db` (SQLite; tables
  `models`, `settings`, `export_allowance`), which is what it uses offline. `agent` reads the
  same catalog to decide which models may be asked for and what they cost.

A catalog that makes no sense (a default model that is not offered, a price of 0) is refused by
the app, which keeps what it had. What Stripe charges is still set by `update-price.sh` and
`setup-credits.sh`; the catalog only holds the text. Raise `revision` whenever `catalog.json`
changes, so an updated app does not prefer an older saved copy.

For versions up to v0.1.78, `export-allowance` also returns `allowance`: the count signed with `SF_LICENSE_SIGNING_KEY` for the
device id. The app keeps it in the database and checks it against its own device id, so the free
exports left can be used offline; those are sent when it is next online.

```
supabase db push
supabase functions deploy catalog agent export-allowance credits
```

## Signing in and out, and billing

The agent panel's credits menu shows the license email this computer is signed in with, and
offers **Switch account**, **Sign out** and, for Pro, **Manage subscription**:

- Signing in is the same emailed 6-digit code as Export → Activate (`license-activate`).
  Switching keeps the old account until the new one is confirmed, then releases it.
- `license-deactivate` `{ email, device }` removes this computer's activation: it stops using
  that account's credits and the license is free to activate elsewhere. The app deletes its key
  and email too (`sf_license::sign_out`).
- `billing-portal` `{ email, device }` → `{ url }` opens Stripe's customer portal (cancel at the
  end of the period, change the card, invoices) for a computer activated for that email only.
  It uses the account's default portal configuration (`PORTAL_RETURN_URL` sets where "Return"
  goes; default the pricing page).


## Cloud share links (free)

With Export → "Make a share link too" checked (free for every computer, no sign-in; remembered in `share-with-export` in the
app's config folder), each export is uploaded once it is written and a
`https://bastet.studio/s/<id>` link goes on the clipboard with a desktop notification. An
H.264 MP4 export goes up as it is; a GIF, ProRes or VP9 one is rendered again as MP4 for the link.
A project has one link (`share_links.project`, the project file's id): exporting it again
replaces the video behind the same URL, and the page keeps the old one until the new upload is
complete (`pending_bytes`; `rev` adds `?v=` to the media URLs so the CDN serves the new file).
A link's id is derived from the project id (`share::link_id` / `linkIdFor`), so the app shows
the project's link before anything is uploaded; the share page shows its QR code. A project's
link made before that (random id) is deleted on its next share, for the derived one. The app no longer lists or deletes links (`delete` stays on
the server).

```
 app ──{ device, key, bytes, poster }──▶ share (create) ──▶ presigned PUT URLs (R2, 6 h)
 app ──PUT video.mp4 / poster.jpg──▶ R2 bucket screenforge-shares (never through Supabase)
 app ──{ device, key, id }──▶ share (complete): object size checked → link ready
 viewer ──▶ bastet.studio/s/<id> (functions/s/[id].js, Pages Function)
        ──{ action: get }──▶ share  ·  video from media.screenforge.studio (R2 public domain)
```

- Setup: `backend/setup-share.sh` (bucket, public domain, migration
  `20261113000000_share_links.sql`, secrets, deploy). The page deploys with the site.
- Who: every computer. A link belongs to the export's computer; `bs mcp`'s `export` makes one
  for each MP4 it writes and returns it.
- Owner: requests carry the device id and, when the computer is signed in, its license key.
  With a key (signature checked, bound to that device, the device still the license's active
  computer) the links are the license's; without one they are the computer's own
  (`device:<id>` in `share_links.email`). Device ids are not secrets: whoever knows one can
  list and delete that computer's own links, never a license's.
- Limits: `SHARE_MAX_BYTES` per video (default 2 GiB; Content-Length is signed into the upload
  URL, and `complete` checks the stored size), `SHARE_MAX_ACCOUNT_BYTES` per account (default
  100 GiB), `SHARE_MAX_DEVICE_BYTES` per computer without a license (default 10 GiB). Uploads not completed within a day are removed on the owner's next `create`.
- Links are unlisted: 12 random base62 characters, `noindex` on the page. Views are counted
  by the page (`share_view`). Deleting a link removes both R2 objects and the row.

## ElevenLabs voices

Narration (and the agent's `add_narration`) offers ElevenLabs voices beside the on-device Kokoro
ones. They are read through the `voice` function so the key stays on the server
(`ELEVENLABS_API_KEY`; elevenlabs.io → Developers → API keys, restricted to Text to Speech, Speech to Speech and Audio Isolation (for `voice-enhance`) and Voices: Write (for `my-voice`)).

```
supabase secrets set ELEVENLABS_API_KEY=<key>
supabase functions deploy voice
```

`{ device, voice, text, speed }` returns `{ audio, alignment }`: 16-bit PCM
at 24 kHz (base64) and ElevenLabs' character timing, which the app turns into word timing for
captions. `voice` is the app's id (`el_brian` …); the ElevenLabs voice ids are kept in the
function (premade voices, so any workspace has them) and can change without an app release.
A take is at most 5,000 characters.

Free for everyone. A reading needs no license and takes no credits (credits pay for the agent
only). What it costs us, ElevenLabs' list price for its characters (`eleven_v4` is US$0.08 per
1,000, about 7 cents for a minute of narration), is counted per computer and day in
`voice_usage` (migration `20261125000000`, `supabase db push` before deploying), and the daily
caps on that are the only limit: `ELEVENLABS_DEVICE_DAILY_USD` per computer (default 1, about a
quarter of an hour of narration) and `ELEVENLABS_TOTAL_DAILY_USD` for everyone together
(default 20); 0 turns a cap off. They are apart from the agent's caps. Set `ELEVENLABS_MODEL` /
`ELEVENLABS_USD_PER_1K_CHARS` together to change model (v4 Turbo: `eleven_v4_turbo`, 0.04).
The app keeps each voice's preview in its cache folder, so a preview is counted once.

### Enhancing a recorded voice-over

`voice-enhance` cleans up or re-voices a voice-over the user recorded, keeping their timing,
delivery and accent: `{ device, mode, voice?, audio }`, where `mode` is `clean` (ElevenLabs'
Voice Isolator: noise, echo and hum taken out, still their voice) or `revoice` (Voice Changer,
`eleven_multilingual_sts_v2`, into one of the same `VOICES`), and `audio` is a base64 WAV
(16-bit PCM mono) of at most 120 s. It returns `{ audio: base64 MP3 }`.
The app sends a take in pieces of about 40 s cut where it is quiet, and fits each answer to
the length it sent, so the new file lines up with the recording. Same key, gate and caps as
`voice` (both use `_shared/elevenlabs.ts`).

```
supabase functions deploy voice-enhance
```

ElevenLabs bills both by length, 1,000 characters a minute, so a minute counts as US$0.08 towards
the day (`ELEVENLABS_USD_PER_AUDIO_MINUTE`, measured from the WAV itself;
`ELEVENLABS_STS_MODEL` picks the Voice Changer model).

### My voice (the user's own voice)

`my-voice` makes an ElevenLabs Instant Voice Clone of a user's own voice from voice-overs
they recorded, free, one per license email or per computer without a license (`voice_clones`, migration `20261102000000`), after they
tick a consent box ("this is my own voice…", stored with the row). `{ device, action }`:
`status` → `{ voice }`, `create` with `consent: true`, `samples` (base64 16-bit mono WAVs, 10 s to
3 min in all) and `clean` (Voice Isolator first) → `{ voice }`, replacing an earlier clone;
`delete` removes the clone at ElevenLabs and the row. The clone is named by a hash of the email,
never the email. Making one is free (it takes one of the account's voice slots); speaking in it
counts towards the day like the other voices: `voice` and `voice-enhance` take `voice: "my_voice"` and look up
the asker's clone.

```
supabase db push
supabase functions deploy my-voice voice voice-enhance
```

The API key also needs **Voices: Write** (to add and delete clones). Clones of users who stop
paying stay until they delete them; the plan's voice-slot limit is the thing to watch.

Licence. ElevenLabs' Free plan has no commercial licence; the workspace needs a paid plan
(Starter or above) before the voices are offered to customers, and enough characters or
usage-based billing for everyone's narration.

### Release emails (new version announcements)

`release-announce` emails every license holder (lifetime licenses, and monthly ones that have
not expired, once per address) when a version is published, so people hear about updates
without checking the changelog. The email lists the release's changes the way the changelog
digest does (the first six, then a link to the rest) and links to the download page. The last
step of `.github/workflows/release.yml` runs `scripts/announce-release.py <tag>` for every
published, non-draft release (the workflow's `announce` input turns it off for one run).

- Once per version: `release_announcements` (migration `20261202000000`) records each version
  sent; a re-run of the workflow sends nothing.
- Unsubscribe: every email has a signed link (and `List-Unsubscribe` one-click headers); the
  address goes into `email_optouts`. License and sign-in emails still go out.
- Sender: `ANNOUNCE_FROM_EMAIL`, else `LICENSE_FROM_EMAIL` (a domain verified in Resend).
- Design: the Resend Template `release-announcement`, filled with variables (the version, six
  change slots, links). `template.ts` beside the function is its source; `--install-template`
  creates or replaces it in Resend and publishes it. Between installs it can be edited in Resend
  (Templates; publish the edit). A real send stops before claiming the version when the template
  is missing.

```
supabase db push
supabase secrets set RELEASE_ANNOUNCE_TOKEN=$(openssl rand -hex 32)   # same value as the GitHub secret
supabase functions deploy release-announce --no-verify-jwt           # unsubscribe links carry no JWT
gh secret set RELEASE_ANNOUNCE_TOKEN                                  # paste the same value
RELEASE_ANNOUNCE_TOKEN=… python3 scripts/announce-release.py --install-template
# see the email first: only to you, nothing recorded
RELEASE_ANNOUNCE_TOKEN=… GH_TOKEN=$(gh auth token) python3 scripts/announce-release.py v0.1.70 --test-to you@example.com
```

**The rename email (one time).** `rebrand.ts` is the "ScreenForge is now Bastet Studio" email, a
Resend Template of its own (`rebrand-bastet-studio`). It is sent by hand after the domain cutover.
The function refuses until bastet.studio is live and screenforge.studio redirects to it (301/308),
sends it once ever (the `rebrand-bastet` row in `release_announcements`), and holds the release
emails until it has gone out.

```
supabase functions deploy release-announce --no-verify-jwt
RELEASE_ANNOUNCE_TOKEN=… python3 scripts/announce-release.py --install-rebrand
RELEASE_ANNOUNCE_TOKEN=… python3 scripts/announce-release.py --rebrand --test-to you@example.com
RELEASE_ANNOUNCE_TOKEN=… python3 scripts/announce-release.py --rebrand          # counts, sends nothing
RELEASE_ANNOUNCE_TOKEN=… python3 scripts/announce-release.py --rebrand --send   # the real one
```

A release left as a draft and published by hand later is not emailed by the workflow: run the
script for its tag.
