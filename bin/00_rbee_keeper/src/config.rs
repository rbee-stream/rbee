//! Configuration management for rbee-keeper
//!
//! Loads config from ~/.config/rbee/config.toml

use anyhow::{Context, Result};
use std::fs;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

pub use keeper_config_contract::KeeperConfig;

/// Keeper config plus file I/O
#[derive(Debug, Clone)]
pub struct Config(KeeperConfig);

impl Deref for Config {
    type Target = KeeperConfig;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Config {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Default for Config {
    fn default() -> Self {
        Self(KeeperConfig::default())
    }
}

impl Config {
    /// Load config from ~/.config/rbee/config.toml, creating a default one if missing
    pub fn load() -> Result<Self> {
        Self::load_from(&Self::config_path()?)
    }

    /// Save config to ~/.config/rbee/config.toml
    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_path()?)
    }

    /// Load config from `path`, creating a default one there if it doesn't exist
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            let config = Self::default();
            config.save_to(path)?;
            return Ok(config);
        }

        let contents = fs::read_to_string(path).context("Failed to read config file")?;
        let keeper_config =
            KeeperConfig::from_toml(&contents).context("Failed to parse config file")?;
        keeper_config.validate().context("Invalid configuration")?;

        Ok(Self(keeper_config))
    }

    /// Save config to `path`, creating parent directories as needed
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context("Failed to create config directory")?;
        }
        let contents = self.0.to_toml().context("Failed to serialize config")?;
        fs::write(path, contents).context("Failed to write config file")?;
        Ok(())
    }

    /// Path to the config file: ~/.config/rbee/config.toml
    pub fn config_path() -> Result<PathBuf> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(dirs::home_dir)
            .context("Failed to determine home directory")?;
        Ok(home.join(".config").join("rbee").join("config.toml"))
    }
}
