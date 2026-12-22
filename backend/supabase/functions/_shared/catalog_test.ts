// deno test backend/supabase/functions/_shared/catalog_test.ts
import { BASE, merge } from "./catalog.ts";

const eq = (a: unknown, b: unknown) => {
  if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(`${JSON.stringify(a)} is not ${JSON.stringify(b)}`);
};
const row = { id: "claude-next", label: "Claude Next", hint: "New", input: "3", output: "15", cache_read: "0.3", fallbacks: true, offered: true, sort: 5 };

Deno.test("empty tables are the base", () => eq(merge([], []), BASE));

Deno.test("a row adds a model, with numbers for prices", () => {
  const c = merge([row], [{ key: "defaultModel", value: "claude-next" }]);
  eq(c.models[0], { id: "claude-next", label: "Claude Next", hint: "New", input: 3, output: 15, cacheRead: 0.3, fallbacks: true, offered: true, sort: 5 });
  eq([c.models.length, c.defaultModel], [BASE.models.length + 1, "claude-next"]);
});

Deno.test("a default that is not on the menu falls to the first that is", () => {
  eq(merge([], [{ key: "defaultModel", value: "typo" }]).defaultModel, "claude-sonnet-5-5");
  eq(merge([{ ...row, id: "claude-sonnet-5-5", offered: false }], []).defaultModel, "claude-opus-5-5");
});

Deno.test("one price changes and the others stay", () => {
  eq(merge([], [{ key: "pricing", value: { pro: "US$9/month" } }]).pricing, { ...BASE.pricing, pro: "US$9/month" });
});
