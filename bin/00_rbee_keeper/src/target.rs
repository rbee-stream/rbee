//! The machine on which a command runs: this one, or one that ssh reaches

use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Exit code of a shell for a program that it does not find, and of [`Target::run`]
pub(crate) const NOT_FOUND: i32 = 127;
/// Of ssh. The last two end a connection that is lost after 30 s, also while a command says nothing.
const SSH_OPTIONS: [&str; 4] =
    ["BatchMode=yes", "ConnectTimeout=10", "ServerAliveInterval=10", "ServerAliveCountMax=3"];
/// Exit code of ssh when it could not run the command
const NO_CONNECTION: i32 = 255;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Target {
    Local,
    /// By its name for ssh
    Ssh(String),
}

/// What a command that ended left behind
#[derive(Debug, Clone)]
pub(crate) struct Done {
    pub(crate) code: i32,
    pub(crate) out: String,
    pub(crate) err: String,
}

impl Done {
    /// Why it failed, in its own words
    pub(crate) fn reason(&self) -> &str {
        let err = self.err.trim();
        err.strip_prefix("Error: ").unwrap_or(err)
    }
}

impl Target {
    pub(crate) fn ssh(alias: &str) -> Result<Self> {
        // ssh would take it as an option.
        if alias.is_empty() || alias.starts_with('-') {
            bail!("'{alias}' is not a name for ssh");
        }
        Ok(Self::Ssh(alias.to_string()))
    }

    /// Run a program and give it `input`. The rbee programs of this machine are beside this one or in ~/.local/bin, and
    /// those of another one in ~/.local/bin or on its PATH. An error when it could not be started; its exit code is for
    /// the caller.
    pub(crate) async fn run(&self, program: &str, args: &[&str], input: &[u8]) -> Result<Done> {
        match self {
            Self::Local => {
                let places = local_places(program)?;
                let Some(path) = places.iter().find(|path| path.is_file()) else {
                    let places: Vec<String> = places.iter().map(|path| path.display().to_string()).collect();
                    let err = format!("There is no {}", places.join(" and no "));
                    return Ok(Done { code: NOT_FOUND, out: String::new(), err });
                };
                run(Command::new(path).args(args), input).await
            }
            Self::Ssh(alias) => run_over_ssh(alias, program, args, input).await,
        }
    }

    /// Where the program is that [`Target::run`] would run
    pub(crate) async fn place(&self, program: &str) -> Result<Option<String>> {
        match self {
            Self::Local => {
                let place = local_places(program)?.into_iter().find(|path| path.is_file());
                Ok(place.map(|path| path.display().to_string()))
            }
            Self::Ssh(_) => {
                let done = self.script(&format!("command -v {}", quote(program)), b"").await?;
                Ok((done.code == 0).then(|| done.out.trim().to_string()))
            }
        }
    }

    /// Run a script for sh and give it `input`.
    pub(crate) async fn script(&self, script: &str, input: &[u8]) -> Result<Done> {
        match self {
            Self::Local => run(Command::new("sh").args(["-c", script]), input).await,
            Self::Ssh(alias) => run_over_ssh(alias, "sh", &["-c", script], input).await,
        }
    }
}

async fn run_over_ssh(alias: &str, program: &str, args: &[&str], input: &[u8]) -> Result<Done> {
    let mut ssh = Command::new("ssh");
    ssh.args(SSH_OPTIONS.iter().flat_map(|option| ["-o", option])).args(["--", alias, &shell_command(program, args)]);
    let done = run(&mut ssh, input).await?;
    if done.code == NO_CONNECTION {
        bail!("Cannot connect to '{alias}' with ssh: {}", done.err.trim());
    }
    Ok(done)
}

/// The address that ssh uses for a machine. This does not connect to it.
pub(crate) async fn ssh_hostname(alias: &str) -> Result<String> {
    let done = run(Command::new("ssh").args(["-G", "--", alias]), b"").await?;
    let hostname = done.out.lines().find_map(|line| line.strip_prefix("hostname "));
    hostname.map(str::to_string).with_context(|| format!("ssh does not tell the address of '{alias}': {}", done.err.trim()))
}

fn local_places(program: &str) -> Result<Vec<PathBuf>> {
    let own = std::env::current_exe()?.parent().context("This program is in no folder")?.join(program);
    let home = std::env::home_dir().context("HOME is not set")?;
    Ok(vec![own, home.join(".local/bin").join(program)])
}

/// One line for the shell of the other machine, which does not have ~/.local/bin on its PATH without a terminal
fn shell_command(program: &str, args: &[&str]) -> String {
    let words = [program].iter().chain(args).map(|word| quote(word)).collect::<Vec<_>>().join(" ");
    format!(r#"env PATH="$HOME/.local/bin:$PATH" {words}"#)
}

pub(crate) fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

async fn run(command: &mut Command, input: &[u8]) -> Result<Done> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let failed = |command: &Command| format!("Could not run {}", command.as_std().get_program().to_string_lossy());
    let mut child = command.spawn().with_context(|| failed(command))?;
    let mut stdin = child.stdin.take().context("it was asked for")?;
    // A program that ends without reading all is judged by its exit code.
    let write = async move {
        let _ = stdin.write_all(input).await;
    };
    let ((), output) = tokio::join!(write, child.wait_with_output());
    let output = output.with_context(|| failed(command))?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    // A signal ended it when there is no code.
    let code = output.status.code().unwrap_or(-1);
    Ok(Done { code, out: text(&output.stdout), err: text(&output.stderr) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_words_arrive_as_they_are() {
        let args = ["a b", "it's", r#""$HOME""#, "`id`", r"\", "", "*", ";exit 1", "--x=$(id)", "two\nlines"];
        let line = shell_command("printf", &[&["%s|"][..], &args].concat());
        let done = run(Command::new("sh").args(["-c", &line]), b"").await.unwrap();
        assert_eq!((done.code, done.out), (0, args.join("|") + "|"));
    }

    #[test]
    fn a_name_can_not_be_an_option_of_ssh() {
        for name in ["-oProxyCommand=id", "-", ""] {
            assert!(Target::ssh(name).is_err(), "{name:?}");
        }
        assert_eq!(Target::ssh("me@box").unwrap(), Target::Ssh("me@box".into()));
    }
}
