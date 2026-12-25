// deno test backend/supabase/functions/release-announce/rebrand_test.ts
import { assert, assertEquals } from "https://deno.land/std@0.190.0/testing/asserts.ts";
import { cutoverMissing, HTML, NEW_SITE, OLD_SITE, TEXT, VARIABLES } from "./rebrand.ts";

const web = (fresh: Response | null, old: Response) => ((url: string | URL | Request) => {
  const r = String(url).startsWith(NEW_SITE) ? fresh : old;
  return r ? Promise.resolve(r) : Promise.reject(new Error("dns"));
}) as typeof fetch;
const moved = (to: string, status = 301) => new Response(null, { status, headers: { location: to } });
const site = () => new Response("<title>Bastet Studio</title>");

Deno.test("the email waits for the cutover", async () => {
  assert(await cutoverMissing(web(null, moved(`${NEW_SITE}/`))), "new site not in DNS");
  assert(await cutoverMissing(web(new Response("parked"), moved(`${NEW_SITE}/`))), "another page at the domain");
  assert(await cutoverMissing(web(site(), site())), "old site still serves itself");
  assert(await cutoverMissing(web(site(), moved(`${NEW_SITE}/`, 302))), "temporary redirect");
  assert(await cutoverMissing(web(site(), moved("https://bastet.studio.example/"))), "another host");
  assertEquals(await cutoverMissing(web(site(), moved(`${NEW_SITE}/`))), null);
});

Deno.test("the template uses only the variables it declares", () => {
  for (const body of [HTML, TEXT]) {
    const used = [...body.matchAll(/\{\{\{(\w+)\}\}\}/g)].map((m) => m[1]);
    assertEquals([...new Set(used)], VARIABLES.map((v) => v.key));
    assert(!body.includes(OLD_SITE));
  }
});
