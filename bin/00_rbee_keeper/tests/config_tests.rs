//! Config loading, saving and validation.
//!
//! Every test works on a file in its own temp dir via `load_from`/`save_to`, so tests
//! never touch the real ~/.config/rbee and never change process-wide `HOME`.

use anyhow::Result;
use rbee_keeper::Config;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

fn config_file(dir: &TempDir) -> PathBuf {
    dir.path().join(".config/rbee/config.toml")
}

#[test]
fn load_creates_default_when_missing() -> Result<()> {
    let dir = TempDir::new()?;
    let path = config_file(&dir);

    let config = Config::load_from(&path)?;

    assert_eq!(config.queen_url(), "http://localhost:7833");
    assert!(path.exists(), "default config should be written to disk");
    Ok(())
}

#[test]
fn load_reads_queen_port() -> Result<()> {
    let dir = TempDir::new()?;
    let path = config_file(&dir);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, "queen_port = 9999\n")?;

    let config = Config::load_from(&path)?;

    assert_eq!(config.queen_url(), "http://localhost:9999");
    Ok(())
}

#[test]
fn load_rejects_invalid_toml() -> Result<()> {
    let dir = TempDir::new()?;
    let path = config_file(&dir);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, "invalid toml {{{{{ content")?;

    let err = Config::load_from(&path).unwrap_err();

    assert!(err.to_string().contains("parse"), "unexpected error: {err}");
    Ok(())
}

#[test]
fn load_rejects_privileged_port() -> Result<()> {
    let dir = TempDir::new()?;
    let path = config_file(&dir);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, "queen_port = 80\n")?;

    assert!(Config::load_from(&path).is_err());
    Ok(())
}

#[test]
fn save_creates_parent_directories() -> Result<()> {
    let dir = TempDir::new()?;
    let path = config_file(&dir);

    Config::default().save_to(&path)?;

    assert!(path.exists());
    Ok(())
}

#[test]
fn save_then_load_roundtrips() -> Result<()> {
    let dir = TempDir::new()?;
    let path = config_file(&dir);

    let mut config = Config::default();
    config.queen_port = 12345;
    config.save_to(&path)?;

    assert_eq!(Config::load_from(&path)?.queen_port, 12345);
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_to_readonly_directory_fails() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    // Root ignores directory permissions, so the check is meaningless there.
    if nix_is_root() {
        return Ok(());
    }

    let dir = TempDir::new()?;
    let config_dir = dir.path().join("ro");
    fs::create_dir_all(&config_dir)?;
    fs::set_permissions(&config_dir, fs::Permissions::from_mode(0o555))?;

    let result = Config::default().save_to(&config_dir.join("config.toml"));

    fs::set_permissions(&config_dir, fs::Permissions::from_mode(0o755))?;
    assert!(result.is_err());
    Ok(())
}

#[cfg(unix)]
fn nix_is_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}

#[test]
fn config_path_is_under_home_config() -> Result<()> {
    let path = Config::config_path()?;
    assert!(path.ends_with(".config/rbee/config.toml"), "got {}", path.display());
    Ok(())
}
