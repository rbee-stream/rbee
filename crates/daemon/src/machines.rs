//! The machines whose hives the queen of this account calls: this one, those that `rbee hive add` put in
//! ~/.config/rbee/machines.json, and those in `RBEE_HIVES`, which go before the file.

use crate::settings::{read_if_present, write_private};
use crate::{instance, Address, Daemon, Source, HIVE};
use anyhow::{bail, Context, Result};
use rbee_contract::{ErrorCode, JobError, MachineSource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use url::Url;

/// Name of the machine that this program runs on
pub const LOCALHOST: &str = "localhost";

/// The command that installs the programs on the machine called `name`
pub fn install_command(name: &str) -> String {
    match name {
        LOCALHOST => "curl -fsSL https://rbee.stream/install | sh".into(),
        _ => format!("rbee hive install {name}"),
    }
}

/// The command that gives a daemon on the machine called `name` the version of this program
pub fn update_command(name: &str, daemon: &Daemon) -> String {
    let install = install_command(name);
    match name {
        LOCALHOST => format!("{install} && rbee {} restart", daemon.name),
        // This starts a hive that runs there again.
        _ => install,
    }
}

#[derive(Clone, PartialEq)]
pub struct Machine {
    pub name: String,
    /// Where its hive answers, or why the one of this machine does not
    pub address: Result<Address, JobError>,
    /// Name of the machine for ssh
    pub ssh: Option<String>,
    pub source: MachineSource,
}

impl Machine {
    pub fn url(&self) -> Option<&str> {
        self.address.as_ref().ok().map(|address| address.url.as_str())
    }
}

/// A machine as the file has it
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ssh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
}

/// All machines, by name. `queen` has the settings of the queen.
pub fn load(queen: &Source) -> Result<Vec<Machine>> {
    let mut machines = BTreeMap::new();
    for Entry { name, url, ssh, token } in read_file(&file(queen))? {
        let machine = Machine { name, address: Ok(Address { url, token }), ssh, source: MachineSource::File };
        machines.insert(machine.name.clone(), machine);
    }
    for (name, url) in environment(queen)? {
        let token = queen.get("RBEE_TOKEN").map(str::to_string);
        let address = Ok(Address { url, token });
        let machine = Machine { name, address, ssh: None, source: MachineSource::Environment };
        machines.insert(machine.name.clone(), machine);
    }
    let address = instance::read(&queen.state_dir, &HIVE)?.address(&HIVE);
    let local = Machine { name: LOCALHOST.into(), address, ssh: None, source: MachineSource::Local };
    machines.insert(local.name.clone(), local);
    Ok(machines.into_values().collect())
}

/// The machine called `name`
pub fn find(machines: Vec<Machine>, name: &str) -> Result<Machine, JobError> {
    let known: Vec<String> = machines.iter().map(|machine| machine.name.clone()).collect();
    machines.into_iter().find(|machine| machine.name == name).ok_or_else(|| {
        let message = format!(
            "Unknown machine '{name}'. Known machines: {}. Add it with: rbee hive add {name} http://<address>:{}",
            known.join(", "),
            HIVE.default_port
        );
        JobError::new(ErrorCode::NotFound, message)
    })
}

/// Put a machine in the file, in place of the one that had its name, whose `ssh` stays when none is given. Returns
/// whether there was one.
pub fn add(queen: &Source, name: &str, url: &str, ssh: Option<String>, token: Option<String>) -> Result<bool> {
    check_change(queen, name)?;
    let url = check_url(url)?;
    change_file(&file(queen), |entries| {
        let mut entry = Entry { name: name.to_string(), url, ssh, token };
        let Some(before) = entries.iter_mut().find(|entry| entry.name == name) else {
            entries.push(entry);
            return Ok(false);
        };
        entry.ssh = entry.ssh.or(before.ssh.take());
        *before = entry;
        Ok(true)
    })
}

/// Take a machine out of the file.
pub fn remove(queen: &Source, name: &str) -> Result<()> {
    check_change(queen, name)?;
    let path = file(queen);
    change_file(&path, |entries| {
        let before = entries.len();
        entries.retain(|entry| entry.name != name);
        if entries.len() == before {
            bail!("There is no machine '{name}' in {}", path.display());
        }
        Ok(())
    })
}

fn file(queen: &Source) -> PathBuf {
    queen.config_dir.join("machines.json")
}

/// Read the file, change its machines and write it, while no other program does the same.
fn change_file<T>(path: &Path, change: impl FnOnce(&mut Vec<Entry>) -> Result<T>) -> Result<T> {
    // A file of its own, because writing puts a new file in the place of the list.
    let lock = path.with_extension("lock");
    let take = || {
        std::fs::create_dir_all(path.parent().expect("it is in the config folder"))?;
        let file = File::create(&lock)?;
        file.lock()?;
        std::io::Result::Ok(file)
    };
    let _lock = take().with_context(|| format!("Could not lock {}", lock.display()))?;
    let mut entries = read_file(path)?;
    let result = change(&mut entries)?;
    write_private(path, &serde_json::to_string_pretty(&entries)?)?;
    Ok(result)
}

fn read_file(path: &Path) -> Result<Vec<Entry>> {
    let Some(text) = read_if_present(path)? else { return Ok(Vec::new()) };
    let read = || {
        let mut entries: Vec<Entry> = serde_json::from_str(&text)?;
        for entry in &mut entries {
            check_name(&entry.name)?;
            entry.url = check_url(&entry.url)?;
        }
        anyhow::Ok(entries)
    };
    read().with_context(|| path.display().to_string())
}

/// Name and address of each machine in `RBEE_HIVES`: `gpu=http://100.64.0.19:7835,mac=http://...`
fn environment(queen: &Source) -> Result<Vec<(String, String)>> {
    let parse = |entry: &str| {
        let Some((name, url)) = entry.split_once('=') else {
            bail!("RBEE_HIVES: '{entry}' is not name=http://host:port")
        };
        let checked = || anyhow::Ok((check_name(name.trim())?.to_string(), check_url(url)?));
        checked().with_context(|| format!("RBEE_HIVES: '{entry}'"))
    };
    queen.list("RBEE_HIVES").map(parse).collect()
}

/// Fails when the file can not have a machine with this name.
pub fn check_change(queen: &Source, name: &str) -> Result<()> {
    check_name(name)?;
    if environment(queen)?.iter().any(|(set, _)| set == name) {
        bail!("'{name}' is set by RBEE_HIVES in {}. Change it there.", queen.place_of("RBEE_HIVES"));
    }
    Ok(())
}

fn check_name(name: &str) -> Result<&str> {
    if name == LOCALHOST {
        bail!("'{LOCALHOST}' is always the hive of this machine");
    }
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c.is_control() || ",=".contains(c)) {
        bail!("'{name}' is not a name for a machine: it must have a letter and no space, comma or =");
    }
    Ok(name)
}

/// The address of a hive, to which a path can be added
fn check_url(text: &str) -> Result<String> {
    let text = text.trim();
    let valid = Url::parse(text).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    });
    if !valid {
        bail!("'{text}' is not an address like http://192.168.1.5:{}", HIVE.default_port);
    }
    Ok(text.trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QUEEN;
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;

    /// The settings of a queen with this home folder and environment
    fn queen(home: &Path, env: &[(&str, &str)]) -> Source {
        let mut env: HashMap<_, _> =
            env.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        env.insert("HOME".into(), home.display().to_string());
        Source::read(&QUEEN, env).unwrap()
    }

    /// Name, address, token and source of each machine but this one
    fn others(queen: &Source) -> Vec<(String, String, String, MachineSource)> {
        let others = load(queen).unwrap().into_iter().filter(|machine| machine.name != LOCALHOST);
        let row = |machine: Machine| {
            let Address { url, token } = machine.address.unwrap();
            (machine.name, url, token.unwrap_or_default(), machine.source)
        };
        others.map(row).collect()
    }

    fn machine(name: &str, url: &str, token: &str, source: MachineSource) -> (String, String, String, MachineSource) {
        (name.into(), url.into(), token.into(), source)
    }

    #[test]
    fn a_machine_is_added_changed_and_removed() {
        let home = tempfile::tempdir().unwrap();
        let queen = queen(home.path(), &[]);
        assert!(others(&queen).is_empty());

        assert!(!add(&queen, "gpu", "http://10.0.0.5:7835/", Some("box".into()), Some("t1".into())).unwrap());
        assert!(!add(&queen, "mac", " https://mac\n", None, None).unwrap());
        let path = home.path().join(".config/rbee/machines.json");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(load(&queen).unwrap()[0].ssh.as_deref(), Some("box"));
        let mac = machine("mac", "https://mac", "", MachineSource::File);
        let gpu = machine("gpu", "http://10.0.0.5:7835", "t1", MachineSource::File);
        assert_eq!(others(&queen), [gpu, mac.clone()]);

        assert!(add(&queen, "gpu", "http://10.0.0.5:7999", None, Some("t2".into())).unwrap());
        let gpu = machine("gpu", "http://10.0.0.5:7999", "t2", MachineSource::File);
        assert_eq!(others(&queen), [gpu, mac.clone()]);
        assert_eq!(load(&queen).unwrap()[0].ssh.as_deref(), Some("box"));
        add(&queen, "gpu", "http://10.0.0.5:7999", Some("other".into()), None).unwrap();
        assert_eq!(load(&queen).unwrap()[0].ssh.as_deref(), Some("other"));

        remove(&queen, "gpu").unwrap();
        assert_eq!(others(&queen), [mac]);
        assert!(remove(&queen, "gpu").unwrap_err().to_string().contains("no machine 'gpu'"));
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn changes_at_the_same_time_all_stay() {
        let home = tempfile::tempdir().unwrap();
        let queen = queen(home.path(), &[]);
        let names = |kind: &str| (0..8).map(|n| format!("{kind}{n}")).collect::<Vec<_>>();
        for name in names("old") {
            add(&queen, &name, "http://10.0.0.5:7835", None, None).unwrap();
        }
        std::thread::scope(|scope| {
            for (old, new) in names("old").into_iter().zip(names("new")) {
                let queen = &queen;
                scope.spawn(move || remove(queen, &old).unwrap());
                scope.spawn(move || add(queen, &new, "http://10.0.0.5:7835", None, None).unwrap());
            }
        });
        let left: Vec<String> = others(&queen).into_iter().map(|(name, ..)| name).collect();
        assert_eq!(left, names("new"));
    }

    #[test]
    fn the_environment_adds_machines_that_the_file_never_gets() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join(".config/rbee");
        let hives = ("RBEE_HIVES", " gpu = http://10.0.0.6:7835/ ,, mac=https://mac");
        let from_env = queen(home.path(), &[hives, ("RBEE_TOKEN", "shared")]);
        let expected = [
            machine("gpu", "http://10.0.0.6:7835", "shared", MachineSource::Environment),
            machine("mac", "https://mac", "shared", MachineSource::Environment),
        ];
        assert_eq!(others(&from_env), expected);
        assert!(!folder.exists());

        add(&queen(home.path(), &[]), "gpu", "http://10.0.0.5:7835", None, Some("own".into())).unwrap();
        assert_eq!(others(&from_env), expected);
        for error in [
            add(&from_env, "gpu", "http://10.0.0.7:7835", None, None).unwrap_err(),
            remove(&from_env, "gpu").unwrap_err(),
        ] {
            assert_eq!(error.to_string(), "'gpu' is set by RBEE_HIVES in the environment. Change it there.");
        }
        add(&from_env, "server", "http://10.0.0.8:7835", None, None).unwrap();
        let text = std::fs::read_to_string(folder.join("machines.json")).unwrap();
        assert!(text.contains("10.0.0.5") && text.contains("10.0.0.8"), "{text}");
        assert!(!text.contains("10.0.0.6") && !text.contains("mac") && !text.contains("shared"), "{text}");

        std::fs::write(folder.join("queen.env"), "RBEE_HIVES=mac=https://mac\nRBEE_TOKEN=shared\n").unwrap();
        let from_file = queen(home.path(), &[]);
        assert!(others(&from_file).contains(&expected[1]));
        let error = remove(&from_file, "mac").unwrap_err().to_string();
        assert!(error.contains(&format!("in {}", folder.join("queen.env").display())), "{error}");
    }

    #[test]
    fn each_machine_has_its_own_command_for_another_version() {
        assert_eq!(update_command("gpu", &HIVE), "rbee hive install gpu");
        let here = install_command(LOCALHOST);
        assert_eq!(here, "curl -fsSL https://rbee.stream/install | sh");
        assert_eq!(update_command(LOCALHOST, &HIVE), format!("{here} && rbee hive restart"));
        assert_eq!(update_command(LOCALHOST, &QUEEN), format!("{here} && rbee queen restart"));
    }

    #[test]
    fn a_wrong_name_or_address_is_refused_wherever_it_stands() {
        let home = tempfile::tempdir().unwrap();
        let plain = queen(home.path(), &[]);
        for name in ["localhost", "", "a b", "a,b", "a=b"] {
            assert!(add(&plain, name, "http://10.0.0.5:7835", None, None).is_err(), "{name:?}");
        }
        for url in ["10.0.0.5", "10.0.0.5:7835", "ftp://gpu", "http://", "http://me:pw@gpu", "http://gpu?a=b"] {
            let error = add(&plain, "gpu", url, None, None).unwrap_err().to_string();
            assert!(error.contains(url), "{error}");
        }
        assert!(remove(&plain, "localhost").is_err());
        for hives in ["gpu", "=http://x", "gpu=10.0.0.5", "localhost=http://127.0.0.1:7835"] {
            let error = load(&queen(home.path(), &[("RBEE_HIVES", hives)])).err().unwrap();
            assert!(format!("{error:#}").starts_with(&format!("RBEE_HIVES: '{hives}'")), "{error:#}");
        }

        let path = home.path().join(".config/rbee/machines.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for text in ["{", r#"[{"name": "gpu", "url": "gpu"}]"#, r#"[{"name": "gpu", "url": "http://gpu", "tokne": "t"}]"#] {
            std::fs::write(&path, text).unwrap();
            assert!(format!("{:#}", load(&plain).err().unwrap()).starts_with(&path.display().to_string()));
            assert!(add(&plain, "mac", "http://mac", None, None).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn an_unknown_machine_is_told_with_the_known_ones() {
        let home = tempfile::tempdir().unwrap();
        let queen = queen(home.path(), &[("RBEE_HIVES", "gpu=http://10.0.0.6:7835")]);
        assert!(find(load(&queen).unwrap(), "gpu").is_ok());
        let error = find(load(&queen).unwrap(), "gpx").err().unwrap();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert!(error.message.contains("gpu, localhost") && error.message.contains("rbee hive add gpx"), "{error}");
    }
}
