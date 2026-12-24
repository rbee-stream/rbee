//! The hives on other machines. The queen follows their telemetry itself, so they never need to reach the queen.
//! The hive of this machine announces itself with `POST /v1/hive/ready`.

use anyhow::{bail, Result};
use rbee_daemon::Source;

/// Name and address of each hive in `RBEE_HIVES`
pub(crate) fn configured_hives(source: &Source) -> Result<Vec<(String, String)>> {
    let hives = parse_hives(source.get("RBEE_HIVES").unwrap_or_default())?;
    if !hives.is_empty() && source.get("RBEE_TOKEN").is_none() {
        tracing::warn!("RBEE_HIVES is set but RBEE_TOKEN is not: a hive on another machine asks for its token");
    }
    Ok(hives)
}

/// `gpu=http://100.64.0.19:7835,mac=http://...`
fn parse_hives(value: &str) -> Result<Vec<(String, String)>> {
    let parse = |entry: &str| match entry.split_once('=') {
        Some((name, url)) if !name.trim().is_empty() && url.trim().starts_with("http") => {
            Ok((name.trim().to_string(), url.trim().trim_end_matches('/').to_string()))
        }
        _ => bail!("RBEE_HIVES: '{entry}' is not name=http://host:port"),
    };
    value.split(',').map(str::trim).filter(|entry| !entry.is_empty()).map(parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hives_are_names_with_an_address() {
        let hives = parse_hives(" gpu = http://10.0.0.5:7835/ ,, mac=https://mac").unwrap();
        let pair = |name: &str, url: &str| (name.to_string(), url.to_string());
        assert_eq!(hives, [pair("gpu", "http://10.0.0.5:7835"), pair("mac", "https://mac")]);
        assert!(parse_hives("").unwrap().is_empty());
        for wrong in ["gpu", "=http://x", "gpu=10.0.0.5"] {
            assert!(parse_hives(wrong).unwrap_err().to_string().contains(wrong));
        }
    }
}
