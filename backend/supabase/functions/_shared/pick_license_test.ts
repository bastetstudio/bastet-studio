// deno test backend/supabase/functions/_shared/pick_license_test.ts
import { pickLicense } from "./pick_license.ts";

const lifetime = { plan: "lifetime", expires_at: null };
const monthly = (expires_at: string) => ({ plan: "monthly", expires_at });
const today = "2026-12-22";

function same(got: unknown, want: unknown) {
  if (got !== want) throw new Error(`got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
}

Deno.test("an expired monthly license does not hide a lifetime one", () => {
  same(pickLicense([monthly("2026-12-19"), lifetime], today), lifetime);
});

Deno.test("a live monthly license comes before a lifetime one, whichever is newer", () => {
  const pro = monthly("2027-01-10");
  same(pickLicense([pro, lifetime], today), pro);
  same(pickLicense([lifetime, pro], today), pro);
});

Deno.test("the newest renewal counts, through its last day", () => {
  const last = monthly(today);
  same(pickLicense([last, monthly("2026-11-20")], today), last);
});

Deno.test("only expired licenses: the newest; none: null", () => {
  const newest = monthly("2026-12-19");
  same(pickLicense([newest, monthly("2026-11-19")], today), newest);
  same(pickLicense([], today), null);
});
