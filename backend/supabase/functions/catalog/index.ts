// The AI models and prices for the app, asked for each time it starts (crates/sf-license,
// `sync_catalog`) and kept in its local database. Nothing here is about the computer that asks.
import { serve } from "https://deno.land/std@0.190.0/http/server.ts";
import { cors, db, json } from "../_shared/activation.ts";
import { loadCatalog } from "../_shared/catalog.ts";

serve(async (req) => {
  if (req.method === "OPTIONS") return new Response(null, { headers: cors });
  return json(await loadCatalog(db()));
});
