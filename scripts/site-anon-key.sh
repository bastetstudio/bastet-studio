#!/usr/bin/env bash
# Put the Supabase anon key into site/ and functions/ for a deploy, or take it out again.
# The repo only holds the placeholder __SUPABASE_ANON_KEY__.
#   scripts/site-anon-key.sh fill     # before `wrangler pages deploy`
#   scripts/site-anon-key.sh clear    # after a local deploy, so the key never gets committed
# The key comes from SF_SUPABASE_ANON_KEY or ~/Library/Application Support/ScreenForge/supabase-anon-key.
set -euo pipefail
cd "$(dirname "$0")/.."
KEY=${SF_SUPABASE_ANON_KEY:-$(cat "$HOME/Library/Application Support/ScreenForge/supabase-anon-key" 2>/dev/null || true)}
KEY=$(printf %s "$KEY" | tr -d '[:space:]')
[ -n "$KEY" ] || { echo "SF_SUPABASE_ANON_KEY is not set"; exit 1; }
FILES=$(grep -rl -e '__SUPABASE_ANON_KEY__' -e "$KEY" site functions || true)
[ -n "$FILES" ] || exit 0
case "${1:-}" in
  fill)  echo "$FILES" | while read -r f; do KEY="$KEY" perl -pi -e 's/__SUPABASE_ANON_KEY__/$ENV{KEY}/g' "$f"; done ;;
  clear) echo "$FILES" | while read -r f; do KEY="$KEY" perl -pi -e 's/\Q$ENV{KEY}\E/__SUPABASE_ANON_KEY__/g' "$f"; done ;;
  *) echo "usage: $0 fill|clear"; exit 2 ;;
esac
