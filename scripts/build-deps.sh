#!/usr/bin/env bash
# Prints the project's public Supabase anon key for a local build (crates/sf-license/build.rs
# runs it when SF_SUPABASE_ANON_KEY is not set), and nothing else on stdout. The key is kept in
# the app's data folder, never in the repo; when it is not there yet it is fetched with the
# Supabase CLI (`supabase login` once, with access to the project). Without the CLI or that
# access it prints nothing, and the build goes on without a key.
set -euo pipefail
REF=kxpppjdcqkxpybdawxum
FILE="$HOME/Library/Application Support/ScreenForge/supabase-anon-key"
if [ ! -s "$FILE" ]; then
  command -v supabase >/dev/null && command -v python3 >/dev/null || exit 0
  # the CLI leaves a supabase/ folder where it runs
  TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
  KEY=$(cd "$TMP" && supabase projects api-keys --project-ref "$REF" -o json 2>/dev/null | python3 -c '
import json, sys
t = sys.stdin.read()
keys, _ = json.JSONDecoder().raw_decode(t[t.index("["):])
print(next(k["api_key"] for k in keys if k.get("name") == "anon"))') 2>/dev/null || exit 0
  mkdir -p "$(dirname "$FILE")"
  (umask 077; printf '%s' "$KEY" > "$FILE")
fi
cat "$FILE"
