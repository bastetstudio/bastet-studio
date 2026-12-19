// The Supabase anon key is not kept in this public repo. It comes from SF_SUPABASE_ANON_KEY
// (the release workflow's secret) or, on a developer Mac, from
// ~/Library/Application Support/ScreenForge/supabase-anon-key. Without either the build still
// works; license, agent and share calls then report that the backend is not configured.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=SF_SUPABASE_ANON_KEY");
    let file = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support/ScreenForge/supabase-anon-key"));
    if let Some(f) = &file {
        println!("cargo:rerun-if-changed={}", f.display());
    }
    let key = std::env::var("SF_SUPABASE_ANON_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| file.and_then(|f| std::fs::read_to_string(f).ok()))
        .map(|k| k.trim().to_string())
        .unwrap_or_default();
    println!("cargo:rerun-if-env-changed=SF_REQUIRE_ANON_KEY");
    if key.is_empty() && std::env::var_os("SF_REQUIRE_ANON_KEY").is_some() {
        panic!("SF_SUPABASE_ANON_KEY is required for this build (release workflow secret)");
    }
    if key.is_empty() {
        println!("cargo:warning=SF_SUPABASE_ANON_KEY not set: this build cannot reach the ScreenForge backend");
    }
    println!("cargo:rustc-env=SF_SUPABASE_ANON_KEY={key}");
}
