-- The share-link sitemap pages through ready links oldest first (the `share` function's
-- `sitemap` action), 1,000 at a time: this index keeps every page an index scan.
create index if not exists share_links_ready_idx on public.share_links (created_at, id) where status = 'ready';
