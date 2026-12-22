// Which of an address's licenses counts. An address can hold several: a lifetime one and a
// monthly one, and a row for every renewal.

/** The license in use on `today` (YYYY-MM-DD) from `rows`, newest first: an unexpired monthly
 *  one (Pro: export and the agent), else a lifetime one, else the newest, expired. */
export function pickLicense<T extends { plan: string; expires_at: string | null }>(rows: T[], today: string): T | null {
  const live = rows.filter((r) => r.expires_at === null || r.expires_at >= today);
  return live.find((r) => r.plan === "monthly") ?? live[0] ?? rows[0] ?? null;
}
