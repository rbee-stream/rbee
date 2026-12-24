//! Configuration management for rbee-keeper
//!
//! Loads config from ~/.config/rbee/config.toml

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Content of ~/.config/rbee/config.toml
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Config {
    /// Queen HTTP port
    #[serde(default = "default_queen_port")]
    pub queen_port: u16,
}

fn default_queen_port() -> u16 {
    7833
}

impl Default for Config {
    fn default() -> Self {
        Self { queen_port: default_queen_port() }
    }
}

impl Config {
    /// Get queen URL based on configured port
    pub fn queen_url(&self) -> String {
        format!("http://localhost:{}", self.queen_port)
    }

    /// Validate configuration
    fn validate(&self) -> Result<()> {
        // Port must be in valid range (>= 1024, u16 max is 65535 so no upper check needed)
        if self.queen_port < 1024 {
            anyhow::bail!("Invalid port {}: Port must be >= 1024 (non-privileged)", self.queen_port);
        }

        Ok(())
    }

    /// Parse from TOML string
    fn from_toml(toml_str: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(toml_str)
    }

    /// Serialize to TOML string
    fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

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
        let config = Self::from_toml(&contents).context("Failed to parse config file")?;
        config.validate().context("Invalid configuration")?;

        Ok(config)
    }

    /// Save config to `path`, creating parent directories as needed
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context("Failed to create config directory")?;
        }
        let contents = self.to_toml().context("Failed to serialize config")?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.queen_port, 7833);
    }

    #[test]
    fn test_queen_url() {
        let config = Config { queen_port: 7833 }; // Correct queen port
        assert_eq!(config.queen_url(), "http://localhost:7833");
    }

    #[test]
    fn test_validation_valid() {
        let config = Config { queen_port: 7833 };
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_validation_port_too_low() {
        let config = Config { queen_port: 80 };
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_toml_roundtrip() {
        let config = Config { queen_port: 7833 };

        let toml_str = config.to_toml().unwrap();
        let parsed = Config::from_toml(&toml_str).unwrap();

        assert_eq!(config, parsed);
    }

    #[test]
    fn test_toml_with_defaults() {
        let toml_str = ""; // Empty config should use defaults
        let config = Config::from_toml(toml_str).unwrap();
        assert_eq!(config.queen_port, 7833);
    }
}
