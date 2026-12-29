// The AI models and prices, shared by `catalog` (what the app syncs when it starts), `agent`
// (which models may be asked for, and what they cost) and `export-allowance`. catalog.json is the
// base, also compiled into the app (crates/sf-catalog); the tables catalog_models and
// catalog_settings are laid over it, so a new model or price is a row, not a release.
import type { SupabaseClient } from "https://esm.sh/@supabase/supabase-js@2.57.2";
import base from "./catalog.json" with { type: "json" };

export interface Model {
  id: string;
  label: string;
  hint: string;
  /** US$ per million tokens. */
  input: number;
  output: number;
  cacheRead: number;
  /** Accepts server-side fallbacks. */
  fallbacks: boolean;
  /** On the menu. One that is not may still answer through a fallback, so it needs its price. */
  offered: boolean;
  sort: number;
}

export interface Catalog {
  revision: number;
  defaultModel: string;
  models: Model[];
  pricing: { pro: string; lifetime: string; monthlyCredits: number; freeExports: number };
}

export const BASE: Catalog = base;

// deno-lint-ignore no-explicit-any
type Row = Record<string, any>;

/** `rows` of catalog_models and `settings` of catalog_settings laid over the base. */
export function merge(rows: Row[], settings: Row[]): Catalog {
  const models = new Map(BASE.models.map((m) => [m.id, m]));
  for (const r of rows) {
    models.set(r.id, {
      id: r.id,
      label: r.label,
      hint: r.hint,
      input: Number(r.input),
      output: Number(r.output),
      cacheRead: Number(r.cache_read),
      fallbacks: r.fallbacks,
      offered: r.offered,
      sort: r.sort,
    });
  }
  const setting = (key: string) => settings.find((s) => s.key === key)?.value;
  const all = [...models.values()].sort((a, b) => a.sort - b.sort);
  const wanted = setting("defaultModel") ?? BASE.defaultModel;
  // Auto needs a model that is on the menu, whatever the tables say
  const defaultModel = all.some((m) => m.offered && m.id === wanted) ? wanted : all.find((m) => m.offered)?.id;
  if (!defaultModel) return BASE;
  return { revision: BASE.revision, defaultModel, models: all, pricing: { ...BASE.pricing, ...setting("pricing") } };
}

/** The model that answers a request for `id`: itself, or when it was taken off the menu, the one
 * offered now from its family (claude-opus-…). Apps that still ask for the old one keep working. */
export function answering(catalog: Catalog, id: string): Model | undefined {
  const family = id.match(/^claude-[a-z]+-/)?.[0];
  return catalog.models.find((m) => m.offered && m.id === id) ??
    (family && catalog.models.some((m) => m.id === id) ? catalog.models.find((m) => m.offered && m.id.startsWith(family)) : undefined);
}

let cached: { at: number; catalog: Catalog } | null = null;

/** The catalog now (kept for a minute per instance). Without the tables, the last one or the base. */
export async function loadCatalog(db: SupabaseClient): Promise<Catalog> {
  if (cached && Date.now() - cached.at < 60_000) return cached.catalog;
  const [m, s] = await Promise.all([db.from("catalog_models").select("*"), db.from("catalog_settings").select("key, value")]);
  if (m.error || s.error) {
    console.error("catalog", m.error?.message ?? s.error?.message);
    return cached?.catalog ?? BASE;
  }
  cached = { at: Date.now(), catalog: merge(m.data ?? [], s.data ?? []) };
  return cached.catalog;
}
