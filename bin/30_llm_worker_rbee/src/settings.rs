//! What a hive tells its workers in their environment

use anyhow::{ensure, Context};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// Where a worker listens and what callers must show it
#[derive(Debug, PartialEq, Eq)]
pub struct Settings {
    pub addr: SocketAddr,
    /// Empty when there is no secret
    pub token: String,
}

impl Settings {
    /// The address is `RBEE_WORKER_BIND_ADDR`, else the hive's `RBEE_BIND_ADDR`, else loopback. The secret is
    /// `RBEE_TOKEN`.
    ///
    /// # Errors
    /// The address is not an IP address, or it opens the worker to the network without a secret.
    pub fn from_env(port: u16) -> anyhow::Result<Self> {
        Self::read(port, |name| std::env::var(name).ok())
    }

    fn read(port: u16, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let setting = |name| var(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
        let ip = match setting("RBEE_WORKER_BIND_ADDR").or_else(|| setting("RBEE_BIND_ADDR")) {
            Some(value) => value.parse().with_context(|| format!("'{value}' is not an address to listen on"))?,
            None => IpAddr::from(Ipv4Addr::LOCALHOST),
        };
        let token = setting("RBEE_TOKEN").unwrap_or_default();
        ensure!(
            ip.is_loopback() || !token.is_empty(),
            "Listening on {ip} opens this worker to the network, so it needs a secret: set RBEE_TOKEN to that of its hive"
        );
        Ok(Self { addr: SocketAddr::new(ip, port), token })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(env: &[(&str, &str)]) -> Result<(String, String), String> {
        let var = |name: &str| env.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_string());
        let settings = Settings::read(8090, var).map_err(|error| error.to_string())?;
        Ok((settings.addr.to_string(), settings.token))
    }

    #[test]
    fn the_network_needs_a_secret() {
        for name in ["RBEE_BIND_ADDR", "RBEE_WORKER_BIND_ADDR"] {
            for (ip, addr) in [("0.0.0.0", "0.0.0.0:8090"), ("10.9.9.9", "10.9.9.9:8090"), ("::", "[::]:8090")] {
                for token in ["", " "] {
                    let error = read(&[(name, ip), ("RBEE_TOKEN", token)]).unwrap_err();
                    assert!(error.contains("set RBEE_TOKEN"), "{error}");
                }
                assert_eq!(read(&[(name, ip), ("RBEE_TOKEN", "t")]), Ok((addr.into(), "t".into())));
            }
        }
        assert_eq!(read(&[]), Ok(("127.0.0.1:8090".into(), String::new())));
        assert_eq!(read(&[("RBEE_BIND_ADDR", "::1")]), Ok(("[::1]:8090".into(), String::new())));
    }

    #[test]
    fn the_address_of_the_workers_goes_before_that_of_the_hive() {
        let env = [("RBEE_WORKER_BIND_ADDR", "127.0.0.2"), ("RBEE_BIND_ADDR", "10.9.9.9")];
        assert_eq!(read(&env).unwrap().0, "127.0.0.2:8090");
        assert!(read(&[("RBEE_BIND_ADDR", "lan")]).unwrap_err().contains("'lan' is not an address"));
    }
}
