// Agent credits shared by `agent`, `credits`, `create-checkout` and `stripe-webhook` (see the
// agent_credits migration). 1 credit = US$0.01 of Claude usage at list price; prices are set
// for a 50% margin: Pro (US$7.99/month) includes 400 credits a month, packs sell 500 credits
// per US$10. The agent is for everyone: each computer gets free trial credits, and any email
// may buy packs (a computer spends them once it is signed in to that email).
import { SupabaseClient } from "https://esm.sh/@supabase/supabase-js@2.57.2";
import { currentLicense } from "./activation.ts";
import { BASE } from "./catalog.ts";

/** Pro's credits per billing period. */
export const MONTHLY_CREDITS = Number(Deno.env.get("AGENT_MONTHLY_CREDITS") ?? BASE.pricing.monthlyCredits);
/** Free credits each computer gets, spent before its account's (enough to edit one short video). */
export const TRIAL_CREDITS = Number(Deno.env.get("AGENT_TRIAL_CREDITS") ?? "50");
/** License emails that may use the agent without Pro (the team), comma separated. */
const STAFF = (Deno.env.get("AGENT_STAFF_EMAILS") ?? "").split(",").map((e) => e.trim().toLowerCase()).filter(Boolean);

/** Top-up packs: the checkout `plan`, the Stripe price (secret), the credits it adds. */
export const PACKS: Record<string, { priceEnv: string; credits: number; usd: number }> = {
  topup_10: { priceEnv: "STRIPE_PRICE_TOPUP_10", credits: 500, usd: 10 },
  topup_25: { priceEnv: "STRIPE_PRICE_TOPUP_25", credits: 1250, usd: 25 },
  topup_50: { priceEnv: "STRIPE_PRICE_TOPUP_50", credits: 2500, usd: 50 },
};

/** Who pays for a computer's agent requests. */
export interface Payer {
  /** The email the computer is signed in to (a license, or credits only); null: trial credits only. */
  email: string | null;
  /** An active Pro (monthly) license. */
  pro: boolean;
  /** May use the agent: everyone now (the balance decides); kept for older apps. */
  allowed: boolean;
  monthly: number;
  topup: number;
  /** This computer's free credits left (spent first). */
  trial: number;
  /** On AGENT_STAFF_EMAILS. */
  staff: boolean;
}

export function remaining(p: Payer): number {
  return (p.email ? Math.max(p.monthly, 0) + p.topup : 0) + p.trial;
}

/** `email`'s current license is an unexpired Pro (monthly) one. */
async function isPro(db: SupabaseClient, email: string): Promise<boolean> {
  const lic = await currentLicense(db, email);
  const today = new Date().toISOString().slice(0, 10);
  return lic?.plan === "monthly" && (lic.expires_at === null || lic.expires_at >= today);
}

/** True when `email` has bought credits (a credits-only account may sign in without a license). */
export async function hasCredits(db: SupabaseClient, email: string): Promise<boolean> {
  const { count, error } = await db.from("credit_accounts").select("email", { count: "exact", head: true }).eq("email", email.toLowerCase());
  if (error) throw new Error(error.message);
  return (count ?? 0) > 0;
}

/** The account a computer spends from, and its balance. */
export async function payerFor(db: SupabaseClient, device: string): Promise<Payer> {
  const { data: act } = await db.from("license_activations").select("email").eq("device_id", device).order("last_seen_at", { ascending: false }).limit(1).maybeSingle();
  const { data: t } = await db.from("credit_trials").select("used").eq("device_id", device).maybeSingle();
  const trial = Math.max(TRIAL_CREDITS - Number(t?.used ?? 0), 0);
  if (act?.email) {
    const pro = await isPro(db, act.email);
    const { data: bal } = await db.rpc("credits_balance", { p_email: act.email }).maybeSingle();
    // deno-lint-ignore no-explicit-any
    const b = bal as any;
    const live = b?.monthly_until && new Date(b.monthly_until) > new Date();
    // staff (AGENT_STAFF_EMAILS) keep the agent with no balance; everyone else spends credits
    const staff = STAFF.includes(act.email.toLowerCase());
    return { email: act.email, pro, allowed: true, staff, monthly: live ? Number(b.monthly) : 0, topup: Number(b?.topup ?? 0), trial };
  }
  return { email: null, pro: false, allowed: true, staff: false, monthly: 0, topup: 0, trial };
}

/** What the app shows: the balance and what can be bought. */
export function summary(p: Payer) {
  return {
    account: p.email,
    pro: p.pro,
    allowed: p.allowed,
    staff: p.staff,
    monthly: Math.max(p.monthly, 0),
    topup: p.topup,
    trial: p.trial,
    credits: remaining(p),
    monthlyCredits: MONTHLY_CREDITS,
    packs: Object.entries(PACKS).map(([plan, x]) => ({ plan, credits: x.credits, usd: x.usd })),
  };
}
