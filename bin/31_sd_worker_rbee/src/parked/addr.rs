use std::env;
use std::net::{IpAddr, SocketAddr};

fn bind_ip_from(key: &str) -> IpAddr {
    match env::var(key) {
        Ok(s) => s.parse().unwrap_or_else(|_| {
            eprintln!("warning: {key}={s:?} is not an IP address, binding to 127.0.0.1");
            IpAddr::from([127, 0, 0, 1])
        }),
        Err(_) => IpAddr::from([127, 0, 0, 1]),
    }
}

/// Address the worker listens on.
///
/// `RBEE_WORKER_BIND_ADDR`, else the hive's `RBEE_BIND_ADDR`, else loopback.
#[must_use]
pub fn worker_bind_addr(port: u16) -> SocketAddr {
    let key = if env::var_os("RBEE_WORKER_BIND_ADDR").is_some() {
        "RBEE_WORKER_BIND_ADDR"
    } else {
        "RBEE_BIND_ADDR"
    };
    SocketAddr::new(bind_ip_from(key), port)
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test, because the environment is shared by all test threads.
    #[test]
    fn worker_address_follows_the_worker_setting_then_the_hive_setting_then_loopback() {
        env::remove_var("RBEE_WORKER_BIND_ADDR");
        env::remove_var("RBEE_BIND_ADDR");
        assert_eq!(worker_bind_addr(8081).to_string(), "127.0.0.1:8081");

        env::set_var("RBEE_BIND_ADDR", "0.0.0.0");
        assert_eq!(worker_bind_addr(8081).to_string(), "0.0.0.0:8081");

        env::set_var("RBEE_WORKER_BIND_ADDR", "::1");
        assert_eq!(worker_bind_addr(8081).to_string(), "[::1]:8081");

        env::set_var("RBEE_WORKER_BIND_ADDR", "not-an-address");
        assert_eq!(worker_bind_addr(8081).to_string(), "127.0.0.1:8081");

        env::remove_var("RBEE_WORKER_BIND_ADDR");
        env::remove_var("RBEE_BIND_ADDR");
    }
}
