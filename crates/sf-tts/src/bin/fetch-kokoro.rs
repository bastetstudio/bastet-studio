//! Put Kokoro into `SF_KOKORO_DIR` (.cargo/config.toml) for the bundle scripts, and print that
//! folder. Files already there are checked and kept.

use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from(std::env::var_os(sf_tts::KOKORO_DIR_ENV).ok_or_else(|| anyhow::anyhow!("{} is not set; run this through cargo, from the repo", sf_tts::KOKORO_DIR_ENV))?);
    sf_tts::fetch_verified(&dir, |file| eprintln!("→ kokoro {file}"))?;
    println!("{}", dir.display());
    Ok(())
}
