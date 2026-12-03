use anyhow::{Result, bail};
use std::process::Command;

/// Ordre de recherche du token :
/// 1. `GREENER_GITHUB_TOKEN`, `GH_TOKEN`, `GITHUB_TOKEN`
/// 2. `gh auth token` (le CLI GitHub, qui le lit dans le trousseau)
///
/// Le token n'est jamais écrit sur disque par Greener.
pub fn resolve_token() -> Result<String> {
    for var in ["GREENER_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(t) = std::env::var(var) {
            let t = t.trim();
            if !t.is_empty() {
                return Ok(t.to_string());
            }
        }
    }
    match Command::new("gh").args(["auth", "token"]).output() {
        Ok(out) if out.status.success() => {
            let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if t.is_empty() {
                bail!("`gh auth token` n'a renvoyé aucun token. Lance `gh auth login`.");
            }
            Ok(t)
        }
        Ok(out) => bail!(
            "`gh auth token` a échoué : {}. Lance `gh auth login`.",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(_) => bail!(
            "Aucun token GitHub : installe le CLI `gh` et lance `gh auth login`, \
             ou définis GITHUB_TOKEN."
        ),
    }
}
