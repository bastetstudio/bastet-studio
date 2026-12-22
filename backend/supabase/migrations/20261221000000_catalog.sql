-- AI models and prices as data: changing a row here reaches every app the next time it starts,
-- without an app release or a function deploy. The base is _shared/catalog.json; rows here are laid
-- over it by id / key (see _shared/catalog.ts), so an empty table is fine.
--
-- Offer a new model:
--   insert into public.catalog_models (id, label, hint, input, output, cache_read, fallbacks, sort)
--   values ('claude-…', 'Claude …', 'Most capable', 4, 20, 0.2, true, 20);
-- Take one off the menu:      … set offered = false (or insert its row with offered = false)
-- Change what Auto uses:      insert into public.catalog_settings values ('defaultModel', '"claude-…"');
-- Change a price's text:      insert into public.catalog_settings values ('pricing', '{"pro": "US$9.99/month"}');
create table if not exists public.catalog_models (
  id text primary key check (id <> ''),
  label text not null check (label <> ''),
  hint text not null default '',
  -- US$ per million tokens; credits are charged from these
  input numeric not null check (input > 0),
  output numeric not null check (output > 0),
  cache_read numeric not null check (cache_read > 0),
  fallbacks boolean not null default false,
  offered boolean not null default true,
  sort integer not null default 50,
  updated_at timestamptz not null default now()
);
alter table public.catalog_models enable row level security; -- service role only

create table if not exists public.catalog_settings (
  key text primary key check (key in ('defaultModel', 'pricing')),
  value jsonb not null,
  updated_at timestamptz not null default now()
);
alter table public.catalog_settings enable row level security; -- service role only
