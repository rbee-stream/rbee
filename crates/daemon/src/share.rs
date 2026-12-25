//! What makes a hive reachable from other machines: an address in its settings, and the secret that it then needs

use crate::process::{has_unit, settings_for, take_turn};
use crate::settings::{read_if_present, write_private};
use crate::{Source, HIVE};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};

const BIND: &str = "RBEE_BIND_ADDR";

/// Where a hive that is started now listens, and what callers must show
#[derive(Serialize, Deserialize)]
pub struct Shared {
    pub port: u16,
    pub bind: IpAddr,
    pub token: Option<String>,
}

/// Give the hive of this account a secret and an address when its files have none; `bind` goes before an address that
/// they have. A hive that runs notices nothing until it is started again.
pub fn share(env: HashMap<String, String>, bind: Option<IpAddr>) -> Result<Shared> {
    change_files(&env, bind)?;
    shared(env)
}

/// The same without a change
pub fn shared(env: HashMap<String, String>) -> Result<Shared> {
    let settings = settings_for(&HIVE, &env, has_unit(&HIVE, &env)?)?;
    Ok(Shared { port: settings.port, bind: settings.bind, token: settings.token })
}

fn change_files(env: &HashMap<String, String>, bind: Option<IpAddr>) -> Result<()> {
    let files = Source::read(&HIVE, env.clone())?.without_environment();
    let _turn = take_turn(&files.state_dir, &HIVE)?;
    let token_file = files.config_dir.join("token");
    let has_token = files.get(HIVE.token_var).is_some()
        || read_if_present(&token_file)?.is_some_and(|token| !token.trim().is_empty());
    if !has_token {
        write_private(&token_file, &format!("{}\n", new_token()?))?;
    }
    let bind = bind.or_else(|| files.get(BIND).is_none().then_some(Ipv4Addr::UNSPECIFIED.into()));
    let Some(bind) = bind else { return Ok(()) };
    let text = read_if_present(&files.path)?.unwrap_or_default();
    let changed = with_setting(&text, BIND, &bind.to_string());
    if changed != text {
        write_private(&files.path, &changed)?;
    }
    Ok(())
}

fn new_token() -> Result<String> {
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .context("Could not make a token")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The text of a settings file in which `name` has this value, in the place of its first line, and all else stays
fn with_setting(text: &str, name: &str, value: &str) -> String {
    let mut setting = Some(format!("{name}={value}"));
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.split_once('=').is_some_and(|(key, _)| key.trim() == name) {
            lines.extend(setting.take());
        } else {
            lines.push(line.to_string());
        }
    }
    lines.extend(setting);
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    struct Home(tempfile::TempDir);

    impl Home {
        fn new(files: &[(&str, &str)]) -> Self {
            let home = Self(tempfile::tempdir().unwrap());
            std::fs::create_dir_all(home.path("")).unwrap();
            files.iter().for_each(|(name, text)| std::fs::write(home.path(name), text).unwrap());
            home
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(".config/rbee").join(name)
        }

        /// The text of hive.env and of the token file
        fn files(&self) -> [String; 2] {
            ["hive.env", "token"].map(|name| std::fs::read_to_string(self.path(name)).unwrap_or_default())
        }

        /// Address and secret of a hive that is started after this
        fn share(&self, bind: Option<&str>) -> (String, String) {
            let env = HashMap::from([("HOME".to_string(), self.0.path().display().to_string())]);
            change_files(&env, bind.map(|bind| bind.parse().unwrap())).unwrap();
            let settings = settings_for(&HIVE, &env, false).unwrap();
            (settings.bind.to_string(), settings.token.unwrap())
        }
    }

    #[test]
    fn a_new_hive_gets_an_address_and_a_secret_once() {
        let home = Home::new(&[]);
        let env = HashMap::from([("HOME".to_string(), home.0.path().display().to_string())]);
        let shown = shared(env).unwrap();
        assert_eq!((shown.bind.to_string(), shown.token), ("127.0.0.1".into(), None));
        assert_eq!(home.files(), ["", ""]);
        let (bind, token) = home.share(None);
        assert_eq!((bind.as_str(), token.len()), ("0.0.0.0", 64));
        let files = home.files();
        assert_eq!(files, ["RBEE_BIND_ADDR=0.0.0.0\n".to_string(), format!("{token}\n")]);
        for name in ["hive.env", "token"] {
            let mode = std::fs::metadata(home.path(name)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        assert_eq!(home.share(None), (bind, token.clone()));
        assert_eq!(home.files(), files);
        assert_ne!(Home::new(&[]).share(None).1, token);
    }

    #[test]
    fn an_address_and_a_secret_that_are_there_stay() {
        let tailnet = "# mine\nRBEE_BIND_ADDR=100.64.0.7\nHIVE_PORT=7999\n";
        let home = Home::new(&[("hive.env", tailnet), ("token", "made-up\n")]);
        assert_eq!(home.share(None), ("100.64.0.7".into(), "made-up".into()));
        assert_eq!(home.files(), [tailnet, "made-up\n"]);

        let home = Home::new(&[("hive.env", "RBEE_TOKEN=made-up"), ("token", "\n")]);
        assert_eq!(home.share(None), ("0.0.0.0".into(), "made-up".into()));
        assert_eq!(home.files(), ["RBEE_TOKEN=made-up\nRBEE_BIND_ADDR=0.0.0.0\n", "\n"]);
    }

    #[test]
    fn a_given_address_replaces_the_one_in_the_file() {
        let text = "# RBEE_BIND_ADDR=1.1.1.1\n RBEE_BIND_ADDR = 10.0.0.1\nHIVE_PORT=7999\nRBEE_BIND_ADDR=10.0.0.2\n";
        let home = Home::new(&[("hive.env", text), ("token", "made-up")]);
        assert_eq!(home.share(Some("100.64.0.7")).0, "100.64.0.7");
        assert_eq!(home.files()[0], "# RBEE_BIND_ADDR=1.1.1.1\nRBEE_BIND_ADDR=100.64.0.7\nHIVE_PORT=7999\n");
    }
}
