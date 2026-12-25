//! The names of machines in the ssh configuration, which the desktop app suggests. Only ssh itself reads the rest.

use anyhow::{Context, Result};
use std::io::ErrorKind;
use std::path::Path;

/// As in ssh, for a file that includes itself
const DEPTH: usize = 16;

/// The names in ~/.ssh/config, in the order of the file
pub(crate) fn ssh_hosts() -> Result<Vec<String>> {
    names_in(&std::env::home_dir().context("HOME is not set")?)
}

fn names_in(home: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    read(&home.join(".ssh/config"), home, 0, &mut names)?;
    Ok(names)
}

fn read(file: &Path, home: &Path, depth: usize, names: &mut Vec<String>) -> Result<()> {
    let text = match std::fs::read(file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| file.display().to_string()),
    };
    for line in String::from_utf8_lossy(&text).lines() {
        let (keyword, values) = parse(line);
        match keyword.as_str() {
            "host" => {
                for name in values.into_iter().filter(|name| is_name(name)) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            "include" if depth < DEPTH => {
                for pattern in values {
                    let path = match pattern.strip_prefix("~/") {
                        Some(path) => home.join(path),
                        None => home.join(".ssh").join(pattern),
                    };
                    // ssh skips folders and what does not match too.
                    let found = glob::glob(&path.to_string_lossy()).into_iter().flatten().flatten();
                    for file in found.filter(|path| path.is_file()) {
                        read(&file, home, depth + 1, names)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A name of one machine: no pattern, and nothing that ssh takes as an option
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.contains(['*', '?', '!'])
}

/// The keyword of a line in lower case, and its values. `Host a "b c"` and `Host=a` are both allowed.
fn parse(line: &str) -> (String, Vec<String>) {
    let line = line.trim();
    if line.starts_with('#') {
        return Default::default();
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let (keyword, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);

    let mut values = Vec::new();
    let mut value = String::new();
    let mut quoted = false;
    for c in rest.chars() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted && value.is_empty() => break,
            c if c.is_whitespace() && !quoted => values.push(std::mem::take(&mut value)),
            c => value.push(c),
        }
    }
    values.push(value);
    values.retain(|value| !value.is_empty());
    (keyword.to_lowercase(), values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(files: &[(&str, &str)]) -> Vec<String> {
        let home = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = home.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        names_in(home.path()).unwrap()
    }

    #[test]
    fn only_names_of_machines_count() {
        let config = "# Host old\nHost gpu *.lan !bad pc? -x\n  HostName 10.0.0.1\nhost=mac\nHOST \"my box\" gpu # Host no\n\
                      Match host other\nHost *\n";
        assert_eq!(names(&[(".ssh/config", config)]), ["gpu", "mac", "my box"]);
        assert_eq!(names(&[]), Vec::<String>::new());
    }

    #[test]
    fn included_files_are_read_in_their_place() {
        let files = [
            (".ssh/config", "Host first\nInclude conf.d/* ~/work/ssh missing\nHost last\nInclude config\n"),
            (".ssh/conf.d/a", "Host a\n"),
            (".ssh/conf.d/b", "Host b\n"),
            (".ssh/conf.d/old/c", "Host c\n"),
            ("work/ssh", "Host work\n"),
        ];
        assert_eq!(names(&files), ["first", "a", "b", "work", "last"]);
    }
}
