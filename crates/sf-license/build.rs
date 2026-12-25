// The Supabase anon key is not kept in this public repo. It comes from SF_SUPABASE_ANON_KEY
// (the release workflow's secret), from scripts/build-deps.sh (which fetches it with
// the Supabase CLI) or from ~/Library/Application Support/ScreenForge/supabase-anon-key.
// Without any of them the build still works; license, agent and share calls then report that the backend is not configured.
use std::path::{Path, PathBuf};
use std::process::Command;

/// The key printed by scripts/build-deps.sh; `None` without the script or when it fails.
fn key_from_script() -> Option<String> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-deps.sh");
    if !script.is_file() {
        return None;
    }
    println!("cargo:rerun-if-changed={}", script.display());
    let out = match Command::new("bash").arg(&script).output() {
        Ok(out) => out,
        Err(e) => {
            println!("cargo:warning=scripts/build-deps.sh did not run: {e}");
            return None;
        }
    };
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        println!("cargo:warning=scripts/build-deps.sh failed: {}", why.lines().last().unwrap_or("no message"));
        return None;
    }
    String::from_utf8(out.stdout).ok().filter(|k| !k.trim().is_empty())
}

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
        .or_else(key_from_script)
        .or_else(|| file.and_then(|f| std::fs::read_to_string(f).ok()))
        .map(|k| k.trim().to_string())
        .unwrap_or_default();
    println!("cargo:rerun-if-env-changed=SF_REQUIRE_ANON_KEY");
    if key.is_empty() && std::env::var_os("SF_REQUIRE_ANON_KEY").is_some() {
        panic!("SF_SUPABASE_ANON_KEY is required for this build (release workflow secret)");
    }
    if key.is_empty() {
        println!("cargo:warning=SF_SUPABASE_ANON_KEY not set: this build cannot reach the Bastet Studio backend");
    }
    println!("cargo:rustc-env=SF_SUPABASE_ANON_KEY={key}");
}
