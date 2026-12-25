// Free exports without a license: `freeExports` of the catalog per computer, counted here by device (SHA-256
// of the hardware UUID) so a reinstall cannot reset them. The app asks { device } before
// enabling Export → { used, free, allowance }, and sends { device, record: true } after a free export
// finished (exports recorded while offline are sent on the next check). The answer carries
// `allowance`, the same count signed for the device: the app keeps it, so what is left can be
// used offline. A computer that never had an answer from here has no free export, so going
// offline does not unlock export.
// (`free-export` stays for builds up to 0.1.39 and always answers "all used": this is a
// separate endpoint so those builds do not get their old three back.)
import { serve } from "https://deno.land/std@0.190.0/http/server.ts";
import { cors, db, isDevice, json } from "../_shared/activation.ts";
import { loadCatalog } from "../_shared/catalog.ts";
import { signAllowance } from "../_shared/license.ts";

serve(async (req) => {
  if (req.method === "OPTIONS") return new Response(null, { headers: cors });
  const body = await req.json().catch(() => ({}));
  if (!isDevice(body.device)) return json({ error: "This Bastet Studio build cannot identify the computer." }, 400);
  try {
    const client = db();
    const free = (await loadCatalog(client)).pricing.freeExports;
    // unsigned when signing fails: an error here would make the app record the export again
    const answer = async (used: number) => json({ used, free, allowance: await signAllowance(body.device, used, free).catch((e) => (console.error("signAllowance", e), undefined)) });
    if (body.record === true) {
      const { data, error } = await client.rpc("record_free_export", { p_device: body.device });
      if (error) throw new Error(error.message);
      return await answer(Number(data ?? 0));
    }
    const { data, error } = await client.from("free_exports").select("used").eq("device_id", body.device).maybeSingle();
    if (error) throw new Error(error.message);
    return await answer(data?.used ?? 0);
  } catch (e) {
    console.error("export-allowance", e);
    return json({ error: "The license server had a problem. Try again in a moment." }, 500);
  }
});
