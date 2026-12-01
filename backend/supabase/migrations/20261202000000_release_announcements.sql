-- The "new version" email to license holders (`release-announce`, started by the release
-- workflow). One row per version emailed, so a re-run of the workflow never emails twice, and
-- the addresses that unsubscribed from these emails (purchase and sign-in emails still go out).
create table if not exists public.release_announcements (
  version text primary key,
  sent_at timestamptz not null default now(),
  recipients integer not null default 0,
  failed integer not null default 0
);
alter table public.release_announcements enable row level security; -- service role only

create table if not exists public.email_optouts (
  email text primary key, -- lower-cased
  created_at timestamptz not null default now()
);
alter table public.email_optouts enable row level security; -- service role only
