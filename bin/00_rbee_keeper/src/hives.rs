//! The list of machines with a hive, as the user changes and reads it

use anyhow::{Context, Result};
use nix::sys::termios::{tcgetattr, tcsetattr, LocalFlags, SetArg};
use rbee_daemon::{machines, Machine};
use serde_json::{json, Value};
use std::io::{stderr, stdin, BufRead, IsTerminal, Write};

use crate::daemons::queen_settings;

/// Put a machine on the list. Its token comes from stdin.
pub(crate) fn add(name: &str, url: &str, ssh: Option<String>) -> Result<()> {
    let token = read_token()?;
    let with = if token.is_some() { "with" } else { "without" };
    let changed = machines::add(&queen_settings()?, name, url, ssh, token)?;
    let done = if changed { "Changed" } else { "Added" };
    writeln!(stderr(), "{done} '{name}', {with} a token. `rbee status` tells whether the queen reaches it.")?;
    Ok(())
}

pub(crate) fn remove(name: &str) -> Result<()> {
    machines::remove(&queen_settings()?, name)?;
    writeln!(stderr(), "Removed '{name}'")?;
    Ok(())
}

pub(crate) fn list() -> Result<()> {
    let rows: Vec<Value> = machines::load(&queen_settings()?)?.iter().map(row).collect();
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}

/// A machine without its secret
fn row(machine: &Machine) -> Value {
    json!({
        "name": machine.name,
        "url": machine.url,
        "ssh": machine.ssh,
        "has_token": machine.token.is_some(),
        "source": machine.source,
    })
}

/// The first line of stdin; `None` when that is empty. At a terminal it asks, and does not show what is typed.
fn read_token() -> Result<Option<String>> {
    let input = stdin();
    if !input.is_terminal() {
        return first_line(input.lock());
    }
    write!(stderr(), "Token of the hive (empty when it has none): ")?;
    let shown = tcgetattr(&input)?;
    let mut hidden = shown.clone();
    hidden.local_flags.remove(LocalFlags::ECHO);
    tcsetattr(&input, SetArg::TCSAFLUSH, &hidden)?;
    let token = first_line(input.lock());
    tcsetattr(&input, SetArg::TCSAFLUSH, &shown)?;
    writeln!(stderr())?;
    token
}

fn first_line(mut input: impl BufRead) -> Result<Option<String>> {
    let mut line = String::new();
    input.read_line(&mut line).context("Could not read the token")?;
    Ok(Some(line.trim().to_string()).filter(|token| !token.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::MachineSource;

    #[test]
    fn a_token_is_one_line() {
        assert_eq!(first_line(&b" made-up \nmore"[..]).unwrap().as_deref(), Some("made-up"));
        assert_eq!(first_line(&b"\n"[..]).unwrap(), None);
        assert_eq!(first_line(&b""[..]).unwrap(), None);
    }

    #[test]
    fn the_list_tells_the_source_and_not_the_token() {
        let machine = Machine {
            name: "gpu".into(),
            url: Some("http://gpu:7835".into()),
            ssh: None,
            token: Some("made-up".into()),
            source: MachineSource::Environment,
        };
        let expected = json!({
            "name": "gpu", "url": "http://gpu:7835", "ssh": null, "has_token": true, "source": "environment"
        });
        assert_eq!(row(&machine), expected);
    }
}
