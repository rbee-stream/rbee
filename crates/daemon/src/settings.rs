use crate::{instance, Daemon, HIVE};
use anyhow::{bail, ensure, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Display;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{stderr, ErrorKind, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::AsFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Shells differ in these although nobody changed a setting of the daemon, so a change of them counts only in the file.
const OF_SHELLS: [&str; 2] = ["LD_LIBRARY_PATH", "RUST_LOG"];

/// The home folder, from the variables that `var` reads
pub(crate) fn home(var: impl Fn(&str) -> Option<String>) -> Result<PathBuf> {
    var("HOME").map(PathBuf::from).or_else(std::env::home_dir).context("HOME is not set")
}

/// The environment of this process. Variables that are not text are left out: no setting can be one.
pub fn environment() -> HashMap<String, String> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

/// Where the settings of a daemon come from: its environment, then ~/.config/rbee/<hive|queen>.env
#[derive(Clone)]
pub struct Source {
    /// Those of the daemon
    names: &'static [&'static str],
    env: HashMap<String, String>,
    file: HashMap<String, String>,
    /// ~/.config/rbee/<hive|queen>.env
    pub(crate) path: PathBuf,
    /// ~/.config/rbee
    pub config_dir: PathBuf,
    /// ~/.local/share/rbee
    pub data_dir: PathBuf,
    /// ~/.cache
    pub cache_dir: PathBuf,
    /// Folder of the instance records. Only from the environment, because other programs must find it too.
    pub state_dir: PathBuf,
}

impl Source {
    /// `env` is the environment of the process.
    pub fn read(daemon: &Daemon, env: HashMap<String, String>) -> Result<Self> {
        let home = home(|name| env.get(name).cloned())?;
        let (config_dir, data_dir) = (home.join(".config/rbee"), home.join(".local/share/rbee"));
        let cache_dir = home.join(".cache");
        let path = config_dir.join(format!("{}.env", daemon.name));
        let file = match read_if_present(&path)? {
            Some(text) => parse_env_file(&text).with_context(|| path.display().to_string())?,
            None => HashMap::new(),
        };
        let state_dir = instance::state_dir(|name| env.get(name).cloned())?;
        Ok(Self { names: daemon.settings, env, file, path, config_dir, data_dir, cache_dir, state_dir })
    }

    /// The settings of the daemon whose value in the environment is not in the file too, so that one that systemd starts
    /// does not get it
    pub(crate) fn only_in_environment(&self) -> Vec<&'static str> {
        let differs = |name: &&str| {
            let set = value(&self.env, name);
            set.is_some() && set != value(&self.file, name)
        };
        self.names.iter().copied().filter(|name| !OF_SHELLS.contains(name)).filter(differs).collect()
    }

    /// Only the file
    pub(crate) fn without_environment(mut self) -> Self {
        self.env.clear();
        self
    }

    /// The value of a setting. An empty one counts as not set.
    pub fn get(&self, name: &str) -> Option<&str> {
        // The PATH is no setting: each process has one.
        debug_assert!(name == "PATH" || self.names.contains(&name), "{name} is not in the settings of the daemon");
        value(&self.env, name).or_else(|| value(&self.file, name))
    }

    /// What a daemon that starts now has of the settings that are not in [`Settings`], as hashes because some are secret
    pub(crate) fn others(&self, daemon: &Daemon) -> Others {
        let all = other_names(daemon).filter_map(|name| Some((name, self.other(name)?)));
        all.filter(|(name, other)| other.stays(daemon, name)).map(|(name, other)| (name.to_string(), other)).collect()
    }

    /// The settings that a daemon that started with `others` would have in another way when it was started now. One that
    /// only its environment had is not changed when this environment does not have it: shells differ in that.
    pub(crate) fn changed(&self, daemon: &Daemon, others: &Others) -> Vec<&'static str> {
        let differs = |name: &&str| match (others.get(*name), self.other(name)) {
            (Some(was), Some(now)) => was.hash != now.hash,
            (Some(was), None) => !was.from_environment,
            (None, Some(now)) => now.stays(daemon, name),
            (None, None) => false,
        };
        other_names(daemon).filter(differs).collect()
    }

    /// The environment that systemd gives is not known to a command, so for a daemon that it starts only the file counts.
    fn other(&self, name: &str) -> Option<Other> {
        let environment = value(&self.env, name).filter(|_| !OF_SHELLS.contains(&name) && !self.supervised());
        let text = environment.or_else(|| value(&self.file, name))?;
        Some(Other { hash: format!("{:x}", Sha256::digest(text)), from_environment: environment.is_some() })
    }

    /// Where the value of a setting stands, for messages
    pub(crate) fn place_of(&self, name: &str) -> String {
        match self.env.get(name) {
            Some(value) if !value.trim().is_empty() => "the environment".into(),
            _ => self.path.display().to_string(),
        }
    }

    pub fn parse<T: FromStr<Err: Display>>(&self, name: &str) -> Result<Option<T>> {
        let parse = |value: &str| {
            value.parse().map_err(|error| anyhow::anyhow!("{name}={value} is not valid: {error}"))
        };
        self.get(name).map(parse).transpose()
    }

    /// Whether systemd started this process
    pub(crate) fn supervised(&self) -> bool {
        self.env.get("SYSTEMD_EXEC_PID") == Some(&std::process::id().to_string())
    }

    /// Where the log of this process goes
    pub(crate) fn log_place(&self, daemon: &Daemon) -> Option<String> {
        if self.supervised() {
            return Some(format!("journalctl --user -u {}", daemon.unit()));
        }
        let file = daemon.log_file(&self.state_dir);
        let stderr = File::from(stderr().as_fd().try_clone_to_owned().ok()?).metadata().ok()?;
        let same = std::fs::metadata(&file).is_ok_and(|log| (log.dev(), log.ino()) == (stderr.dev(), stderr.ino()));
        same.then(|| file.display().to_string())
    }

    /// The values of a setting that is a list with commas
    pub(crate) fn list(&self, name: &str) -> impl Iterator<Item = &str> {
        self.get(name).unwrap_or_default().split(',').map(str::trim).filter(|item| !item.is_empty())
    }
}

/// The settings that are not in [`Settings`] and have a value, by name
pub(crate) type Others = BTreeMap<String, Other>;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Other {
    /// Of the value
    pub(crate) hash: String,
    /// Else it is from the file.
    pub(crate) from_environment: bool,
}

impl Other {
    /// Whether the daemon keeps the value while it runs. It reads some again from its file.
    fn stays(&self, daemon: &Daemon, name: &str) -> bool {
        self.from_environment || !daemon.read_again.contains(&name)
    }
}

fn other_names(daemon: &Daemon) -> impl Iterator<Item = &'static str> {
    let in_settings = Settings::names(daemon);
    daemon.settings.iter().copied().filter(move |name| !in_settings.contains(name))
}

fn value<'a>(values: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    values.get(name).map(|value| value.trim()).filter(|value| !value.is_empty())
}

/// The text of a file, `None` when there is no such file. One that can not be read is an error: it may hold the secret.
pub(crate) fn read_if_present(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
    }
}

/// What a daemon wrote in a JSON file, `None` when there is no such file. One that can not be read is an error, because
/// the next write would lose what is in it.
pub fn read_kept<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let Some(text) = read_if_present(path)? else { return Ok(None) };
    let kept = serde_json::from_str(&text);
    kept.map(Some).with_context(|| format!("Could not read {}. Repair or delete it", path.display()))
}

/// Write a file that only this account can read, whole or not at all.
pub fn write_private(path: &Path, text: &str) -> Result<()> {
    let write = || {
        std::fs::create_dir_all(path.parent().expect("it is in a folder"))?;
        let new = path.with_added_extension("tmp");
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(new, path)
    };
    write().with_context(|| format!("Could not write {}", path.display()))
}

/// Waits until no other program has the lock on this file, which is made when it is not there. The lock is held as long
/// as the file is open.
pub(crate) fn lock_file(path: &Path) -> Result<File> {
    let lock = || {
        std::fs::create_dir_all(path.parent().expect("it is in a folder"))?;
        let file = File::create(path)?;
        file.lock()?;
        std::io::Result::Ok(file)
    };
    lock().with_context(|| format!("Could not lock {}", path.display()))
}

/// The KEY=value lines of a file that systemd can read as EnvironmentFile
fn parse_env_file(text: &str) -> Result<HashMap<String, String>> {
    let mut values = HashMap::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            bail!("line {} is not KEY=value", number + 1)
        };
        let value = value.trim();
        let quoted = ['"', '\''].iter().find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q));
        values.insert(name.trim().to_string(), quoted.unwrap_or(value).to_string());
    }
    Ok(values)
}

/// What both daemons can be told
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub port: u16,
    pub bind: IpAddr,
    /// The secret that callers must show
    pub token: Option<String>,
    pub allowed_origins: Vec<String>,
    pub trusted_hosts: Vec<String>,
}

impl Settings {
    /// The settings of a daemon from which these come
    fn names(daemon: &Daemon) -> [&'static str; 5] {
        [daemon.port_var, "RBEE_BIND_ADDR", daemon.token_var, "RBEE_ALLOWED_ORIGINS", "RBEE_TRUSTED_HOSTS"]
    }

    /// `port` is the one of the command line. Fails when the daemon would be open to the network without a secret.
    pub fn read(daemon: &'static Daemon, source: &Source, port: Option<u16>) -> Result<Self> {
        let port = match port {
            Some(port) => port,
            None => source.parse(daemon.port_var)?.unwrap_or(daemon.default_port),
        };
        let bind = source.parse("RBEE_BIND_ADDR")?.unwrap_or(Ipv4Addr::LOCALHOST.into());
        let mut token = source.get(daemon.token_var).map(str::to_string);
        if token.is_none() {
            token = read_token_file(daemon, source)?;
        }
        check_bind(daemon, source, bind, token.is_some())?;

        let allowed_origins =
            source.list("RBEE_ALLOWED_ORIGINS").map(origin_of).collect::<Result<_>>()?;
        let trusted_hosts =
            source.list("RBEE_TRUSTED_HOSTS").map(str::to_ascii_lowercase).collect();
        Ok(Self { port, bind, token, allowed_origins, trusted_hosts })
    }
}

/// The secret in the file that a daemon can have for it
pub(crate) fn read_token_file(daemon: &Daemon, source: &Source) -> Result<Option<String>> {
    let Some(name) = daemon.token_file else { return Ok(None) };
    let token = read_if_present(&source.config_dir.join(name))?;
    Ok(token.map(|token| token.trim().to_string()).filter(|token| !token.is_empty()))
}

/// Fails when `bind` opens a port to the network that asks for no secret.
fn check_bind(daemon: &Daemon, source: &Source, bind: IpAddr, has_token: bool) -> Result<()> {
    if bind.is_loopback() || has_token {
        return Ok(());
    }
    let token_var = daemon.token_var;
    let of_hives = HIVE.token_var;
    let has_that = token_var != of_hives && daemon.settings.contains(&of_hives) && source.get(of_hives).is_some();
    let hint = if has_that { format!(" {of_hives} is only what it shows to hives.") } else { String::new() };
    bail!(
        "RBEE_BIND_ADDR={bind} opens this {} to the network, so it needs a secret: set {token_var} too.{hint}",
        daemon.name
    )
}

/// `text` as a browser sends it in the Origin header
fn origin_of(text: &str) -> Result<String> {
    let origin = text.trim_end_matches('/').to_ascii_lowercase();
    let valid = origin.split_once("://").is_some_and(|(scheme, host)| {
        !scheme.is_empty() && !host.is_empty() && !host.contains(['/', '*', '?', '#', '@'])
    });
    ensure!(valid, "RBEE_ALLOWED_ORIGINS: {text} is not an origin like https://app.example");
    // A browser leaves out the port that the scheme has anyway.
    let port = match origin.split_once("://") {
        Some(("http", _)) => ":80",
        Some(("https", _)) => ":443",
        _ => "",
    };
    Ok(origin.strip_suffix(port).unwrap_or(&origin).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QUEEN;

    /// A home folder with these files in .config/rbee
    fn home(files: &[(&str, &str)]) -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join(".config/rbee");
        std::fs::create_dir_all(&folder).unwrap();
        files.iter().for_each(|(name, text)| std::fs::write(folder.join(name), text).unwrap());
        home
    }

    fn settings(
        daemon: &'static Daemon,
        files: &[(&str, &str)],
        env: &[(&str, &str)],
        port: Option<u16>,
    ) -> Result<Settings> {
        let home = home(files);
        let mut env: HashMap<_, _> =
            env.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        env.insert("HOME".into(), home.path().display().to_string());
        Settings::read(daemon, &Source::read(daemon, env)?, port)
    }

    fn refusal(daemon: &'static Daemon, env: &[(&str, &str)]) -> String {
        format!("{:#}", settings(daemon, &[], env, None).err().expect("accepted"))
    }

    #[test]
    fn a_flag_goes_before_the_environment_and_that_before_the_file() {
        let file = [("hive.env", "# port\nHIVE_PORT = \"1003\"\n\nRBEE_BIND_ADDR=127.0.0.3\n")];
        let env = [("HIVE_PORT", "1002")];
        let port = |files: &[_], env: &[_], flag| settings(&HIVE, files, env, flag).unwrap().port;
        assert_eq!(port(&file, &env, Some(1001)), 1001);
        assert_eq!(port(&file, &env, None), 1002);
        assert_eq!(port(&file, &[], None), 1003);
        assert_eq!(port(&[], &[("HIVE_PORT", "")], None), 7835);
        assert_eq!(settings(&HIVE, &file, &env, None).unwrap().bind.to_string(), "127.0.0.3");

        let queen = settings(&QUEEN, &file, &env, None).unwrap();
        assert_eq!((queen.port, queen.bind.to_string()), (7833, "127.0.0.1".into()));
    }

    #[test]
    fn a_value_that_does_not_parse_is_named() {
        assert!(refusal(&QUEEN, &[("QUEEN_PORT", "78x3")]).starts_with("QUEEN_PORT=78x3 is not"));
        assert!(refusal(&HIVE, &[("RBEE_BIND_ADDR", "lan")]).starts_with("RBEE_BIND_ADDR=lan is"));
        for origin in ["*", "app.example", "https://*.example", "https://app.example/page"] {
            let message = refusal(&HIVE, &[("RBEE_ALLOWED_ORIGINS", origin)]);
            assert!(message.starts_with(&format!("RBEE_ALLOWED_ORIGINS: {origin} ")), "{message}");
        }
        let message = settings(&HIVE, &[("hive.env", "A=b\nRBEE_TOKEN\n")], &[], None).err();
        assert!(format!("{:#}", message.unwrap()).ends_with("hive.env: line 2 is not KEY=value"));
    }

    #[test]
    fn each_daemon_has_its_own_secret() {
        let both = [("RBEE_TOKEN", "t"), ("RBEE_API_KEY", "k")];
        let file = [("token", "from-file\n")];
        let token = |daemon, files: &[_], env: &[_]| {
            settings(daemon, files, env, None).unwrap().token.unwrap_or_default()
        };
        assert_eq!(token(&HIVE, &file, &both), "t");
        assert_eq!(token(&HIVE, &file, &both[1..]), "from-file");
        assert_eq!(token(&HIVE, &[("token", "\n")], &[]), "");
        assert_eq!(token(&QUEEN, &file, &both), "k");
        assert_eq!(token(&QUEEN, &file, &both[..1]), "");
    }

    #[test]
    fn a_secret_that_can_not_be_read_is_an_error() {
        let home = home(&[]);
        std::fs::create_dir(home.path().join(".config/rbee/token")).unwrap();
        let env = HashMap::from([("HOME".to_string(), home.path().display().to_string())]);
        let source = Source::read(&HIVE, env).unwrap();
        assert!(Settings::read(&HIVE, &source, None).is_err());
    }

    #[test]
    fn the_network_needs_a_secret() {
        for bind in ["0.0.0.0", "192.168.1.5", "::"] {
            let message = refusal(&HIVE, &[("RBEE_BIND_ADDR", bind), ("RBEE_API_KEY", "k")]);
            assert!(message.ends_with("set RBEE_TOKEN too."), "{message}");
            let message = refusal(&QUEEN, &[("RBEE_BIND_ADDR", bind), ("RBEE_TOKEN", "t")]);
            assert!(message.contains("set RBEE_API_KEY too. RBEE_TOKEN is only"), "{message}");
            let message = refusal(&QUEEN, &[("RBEE_BIND_ADDR", bind)]);
            assert!(message.ends_with("set RBEE_API_KEY too."), "{message}");
            let open = [("RBEE_BIND_ADDR", bind), ("RBEE_TOKEN", "t"), ("RBEE_API_KEY", "k")];
            assert!(settings(&HIVE, &[], &open, None).is_ok());
            assert!(settings(&QUEEN, &[], &open, None).is_ok());
        }
        for bind in ["127.0.0.2", "::1"] {
            assert!(settings(&HIVE, &[], &[("RBEE_BIND_ADDR", bind)], None).is_ok());
        }
    }

    #[test]
    fn the_lists_are_split_and_written_as_a_browser_does() {
        let lists = [
            ("RBEE_ALLOWED_ORIGINS", "https://A.example/, http://b:80, https://c:443/, http://d:443, https://e:80, http://f:8080"),
            ("RBEE_TRUSTED_HOSTS", "Hive.Example"),
        ];
        let hive = settings(&HIVE, &[], &lists, None).unwrap();
        assert_eq!(hive.allowed_origins, ["https://a.example", "http://b", "https://c", "http://d:443", "https://e:80", "http://f:8080"]);
        assert_eq!(hive.trusted_hosts, ["hive.example"]);
    }
}
