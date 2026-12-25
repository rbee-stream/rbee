//! Keeps the documentation equal to the programs: the page with all commands is written from their definitions, and the
//! commands, settings, routes and addresses that people read elsewhere are checked.

use super::Cli;
use clap::{Arg, Command, CommandFactory, Parser};
use rbee_daemon::{Daemon, HIVE, QUEEN};
use std::collections::BTreeSet;
use std::fs::read_to_string;
use std::path::{Path, PathBuf};

const PAGES: &str = "frontend/apps/user-docs/app";
const PROGRAMS: [&str; 3] = ["rbee", "queen-rbee", "rbee-hive"];

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The text files at `path`, or in that folder, that are not made by a build. With their names from the repository on
fn texts(path: &str) -> Vec<(String, String)> {
    let full = repository().join(path);
    if full.is_file() {
        return vec![(path.to_string(), read_to_string(&full).unwrap())];
    }
    let entries = std::fs::read_dir(&full).unwrap_or_else(|error| panic!("{path}: {error}"));
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let made = |name: &String| {
        name.starts_with('.') || ["node_modules", "dist", "out", "target", "gen"].contains(&&**name)
    };
    let text = |name: &String| {
        let endings = [".md", ".ts", ".tsx", ".rs", ".service", ".example", ".yml"];
        full.join(name).is_dir() || endings.iter().any(|ending| name.ends_with(ending))
    };
    names
        .filter(|name| !made(name) && text(name))
        .flat_map(|name| texts(&format!("{path}/{name}")))
        .collect()
}

// The page with all commands

fn cell(text: impl ToString) -> String {
    text.to_string().replace('|', "\\|").replace('\n', " ")
}

fn argument(arg: &Arg) -> String {
    let value = arg
        .get_value_names()
        .and_then(|names| names.first())
        .filter(|_| arg.get_action().takes_values());
    let value = value.map(|name| format!("<{name}>"));
    let name = match (arg.get_short(), arg.get_long()) {
        (Some(short), Some(long)) => format!("-{short}, --{long}"),
        (_, Some(long)) => format!("--{long}"),
        _ => return format!("`{}`", value.expect("an argument without a name has a value")),
    };
    format!("`{}`", [Some(name), value].into_iter().flatten().collect::<Vec<_>>().join(" "))
}

fn meaning(arg: &Arg) -> String {
    let list = |values: Vec<String>| {
        values.iter().map(|value| format!("`{value}`")).collect::<Vec<_>>().join(", ")
    };
    let help = arg.get_help().map(cell).unwrap_or_default();
    let mut parts = vec![help];
    let choices = arg
        .get_possible_values()
        .iter()
        .map(|value| value.get_name().to_string())
        .collect::<Vec<_>>();
    if arg.get_action().takes_values() && !choices.is_empty() {
        parts.push(format!("One of {}", list(choices)));
    }
    let defaults = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if arg.get_action().takes_values() && !defaults.is_empty() {
        parts.push(format!("Default: {}", list(defaults)));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(". ")
}

/// A command with its subcommands. `above` has the arguments that all of them take.
fn describe(command: &mut Command, path: &str, above: &[String], page: &mut String) {
    let level = if path.contains(' ') { "###" } else { "##" };
    let about = command
        .get_long_about()
        .or(command.get_about())
        .unwrap_or_else(|| panic!("{path} has no description"));
    *page += &format!("\n{level} {path}\n\n{about}\n");
    let subcommands = command.get_subcommands().next().is_some();
    if !subcommands || !command.is_subcommand_required_set() {
        let usage = command.render_usage().to_string();
        *page += &format!(
            "\n```text\n{}\n```\n",
            usage.trim_start_matches("Usage: ").replace("\n       ", "\n")
        );
    }
    let aliases: Vec<String> =
        command.get_visible_aliases().map(|alias| format!("`{alias}`")).collect();
    if !aliases.is_empty() {
        *page += &format!("\nAlso: {}\n", aliases.join(", "));
    }
    let named = |arg: &&Arg| !["help", "version"].contains(&arg.get_id().as_str());
    let own = |arg: &&Arg| named(arg) && !above.contains(&arg.get_id().to_string());
    let rows: String = command
        .get_arguments()
        .filter(own)
        .map(|arg| format!("| {} | {} |\n", argument(arg), meaning(arg)))
        .collect();
    if !rows.is_empty() {
        *page += &format!("\n| Argument | Meaning |\n|---|---|\n{rows}");
    }
    let global = command
        .get_arguments()
        .filter(|arg| arg.is_global_set())
        .map(|arg| arg.get_id().to_string());
    let above: Vec<String> = global.collect();
    for command in command.get_subcommands_mut() {
        describe(command, &format!("{path} {}", command.get_name()), &above, page);
    }
}

/// After a change: UPDATE_BINDINGS=1 cargo test -p rbee-keeper
#[test]
fn the_page_with_all_commands_is_current() {
    let mut commands = String::new();
    for (mut command, program) in
        [Cli::command(), queen_rbee::Args::command(), rbee_hive::Args::command()]
            .into_iter()
            .zip(PROGRAMS)
    {
        command = command.disable_help_subcommand(true);
        command.build();
        describe(&mut command, program, &[], &mut commands);
    }
    let path = format!("../../{PAGES}/command-line/page.md");
    let page = read_to_string(repository().join(PAGES).join("command-line/page.md")).unwrap();
    let (start, rest) = page.split_once("docs.rs -->\n").unwrap();
    let (_, end) = rest.split_once("<!-- /commands -->").unwrap();
    crate::check_file(&path, &format!("{start}docs.rs -->\n{commands}\n<!-- /commands -->{end}"));
}

// The commands in texts

/// The words of a line for a shell, up to where its first command ends
fn words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for letter in line.chars() {
        match (letter, quote) {
            (_, Some(open)) if letter == open => quote = None,
            (_, Some(_)) => word.get_or_insert_default().push(letter),
            ('"' | '\'', None) => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            ('#', None) if word.is_none() => break,
            ('|' | ';' | '&', None) => break,
            (' ', None) => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

/// The command for one of our programs with which a line starts, after settings for it
fn command_in(line: &str) -> Option<Vec<String>> {
    let is_setting = |word: &String| {
        let is_name = |name: &str| name.chars().all(|c| c.is_ascii_uppercase() || c == '_');
        word.split_once('=').is_some_and(|(name, _)| is_name(name))
    };
    let mut words: Vec<String> = words(line).into_iter().skip_while(is_setting).collect();
    let program = words.first()?.rsplit('/').next()?.to_string();
    // "rbee stream" is the name of it all.
    let is_command = PROGRAMS.contains(&&*program)
        && words.get(1).is_none_or(|word| !word.starts_with("stream"));
    words[0] = program;
    is_command.then_some(words)
}

/// A command as a text gives it
#[derive(Debug, PartialEq)]
struct Found {
    words: Vec<String>,
    /// To type as it is. In a sentence it can also be only the name of a command
    whole: bool,
}

/// The commands for our programs in a text: lines of a script or of a code block, code between backticks, and the texts
/// and code elements of a page
fn commands_in(name: &str, text: &str) -> Vec<Found> {
    let is_markdown = name.ends_with(".md");
    let is_page = name.ends_with(".ts") || name.ends_with(".tsx");
    let text = text.replace("\\\n", " ");
    let (mut lines, mut prose, mut in_block) = (Vec::new(), String::new(), false);
    for line in text.lines() {
        if is_markdown && line.trim_start().starts_with("```") {
            in_block = !in_block;
        } else if is_markdown && !in_block {
            prose += &format!("{line}\n");
        } else if !is_page {
            let line = line.trim_start_matches(['#', ' ', '$']);
            let line =
                line.strip_prefix("ExecStart=").or(line.strip_prefix("say \"")).unwrap_or(line);
            lines.extend(line.split("&&").map(|part| part.trim().trim_end_matches('"')));
        }
    }
    let after = |open: &'static str, close: &'static [&'static str]| {
        let end = |rest: &str| close.iter().filter_map(|close| rest.find(close)).min();
        text.split(open).skip(1).map(move |rest| rest[..end(rest).unwrap_or(rest.len())].trim())
    };
    // Code in a sentence can go on in the next line.
    let paragraphs: Vec<String> = prose.split("\n\n").map(|text| text.replace('\n', " ")).collect();
    let mut names: Vec<&str> =
        paragraphs.iter().flat_map(|paragraph| paragraph.split('`').skip(1).step_by(2)).collect();
    if !is_markdown {
        names.extend(after("`", &["`", "\n", "\\n"]));
    }
    if is_page {
        lines.extend(after("\\n", &["`", "'", "\n", "\\n"]));
        lines.extend(after("&& ", &["`", "'", "\n", "\\n"]));
        names.extend(after("'", &["'", "\n", "\\n"]));
        names.extend(after("\"", &["\"", "\n", "\\n"]));
        // The first line of several
        lines.extend(text.split('`').skip(1).filter_map(|text| Some(text.split_once("\\n")?.0)));
        names.extend(after(">", &["</"]).map(|text| text.trim_start_matches("$ ")));
    }
    let found = |whole| move |text| Some(Found { words: command_in(text)?, whole });
    lines
        .into_iter()
        .filter_map(found(true))
        .chain(names.into_iter().filter_map(found(false)))
        .collect()
}

/// Why it is not a command
fn error_of(Found { words, whole }: &Found) -> Option<String> {
    use clap::error::ErrorKind::*;
    let (command, error) = match &*words[0] {
        "rbee" => (Cli::command(), Cli::try_parse_from(words).err()),
        "queen-rbee" => (queen_rbee::Args::command(), queen_rbee::Args::try_parse_from(words).err()),
        _ => (rbee_hive::Args::command(), rbee_hive::Args::try_parse_from(words).err()),
    };
    let error = error?;
    let mut named = Some(&command);
    for word in &words[1..] {
        named = named.and_then(|command| command.find_subcommand(word));
    }
    let has_placeholder = words.iter().any(|word| word.contains(['<', '{']));
    let good = match error.kind() {
        DisplayHelp | DisplayVersion => true,
        MissingRequiredArgument | MissingSubcommand | DisplayHelpOnMissingArgumentOrSubcommand => {
            !whole && named.is_some()
        }
        ValueValidation | InvalidValue => has_placeholder,
        _ => false,
    };
    (!good).then(|| error.to_string())
}

#[test]
fn commands_are_found_in_every_kind_of_text() {
    let markdown = "Use `rbee\nstatus` rbee is `x`, or `rbee stream`:\n```bash\nA=b rbee model \\\n  list | cat # rbee x\n\
                    $ curl x\n```\nrbee no\n";
    let script = "# rbee-hive start  # now\nsay \"  rbee infer --model m 'a b'\"\n\
                  ExecStart=%h/.local/bin/queen-rbee run\n# See `rbee hive`\n";
    let page = "const A = 'rbee hive pair-code'\n<code>rbee queen start</code>\n\
                `# on it\\nrbee-hive share\\nrbee queen stop`\n`x && rbee status`\n\
                <p><i>or </i>$ rbee infer --model {M} \"a b\"\n</p>\n`rbee hive list\\nx`\n";
    for (name, text, whole, names) in [
        ("a.md", markdown, &["rbee model list"][..], &["rbee status"][..]),
        (
            "a.sh",
            script,
            &["rbee-hive start", "rbee infer --model m a b", "queen-rbee run"],
            &["rbee hive"],
        ),
        (
            "a.tsx",
            page,
            &["rbee-hive share", "rbee queen stop", "rbee status", "rbee hive list"],
            &["rbee hive list", "rbee hive pair-code", "rbee queen start", "rbee infer --model {M} a b"],
        ),
    ] {
        let found = commands_in(name, text);
        let of = |whole| {
            found
                .iter()
                .filter(move |found| found.whole == whole)
                .map(|found| found.words.join(" "))
        };
        assert_eq!(of(true).collect::<Vec<_>>(), whole, "{name}");
        assert_eq!(of(false).collect::<Vec<_>>(), names, "{name}");
    }
}

#[test]
fn a_wrong_command_is_refused() {
    let is_good =
        |line: &str, whole| error_of(&Found { words: command_in(line).unwrap(), whole }).is_none();
    for line in [
        "rbee install x",
        "rbee can run",
        "rbee worker spawn --modle m",
        "queen-rbee share",
        "rbee worker install x",
        "rbee model --hive box download",
        "rbee worker spawn --device 1",
    ] {
        assert!(!is_good(line, true) && !is_good(line, false), "{line}");
    }
    for name in ["rbee hive", "rbee worker spawn"] {
        assert!(!is_good(name, true) && is_good(name, false), "{name}");
    }
    assert!(is_good("rbee worker install <backend>", true));
}

#[test]
fn every_command_that_people_read_is_one() {
    let mut wrong = Vec::new();
    for (place, at_least) in [
        ("README.md", 25),
        ("CONTRIBUTING.md", 1),
        ("ARCHITECTURE.md", 3),
        ("install.sh", 3),
        ("deploy", 4),
        ("bin", 15),
        (PAGES, 60),
        ("frontend/apps/marketplace/app", 3),
        ("frontend/apps/marketplace/components", 3),
        ("frontend/apps/marketplace/lib", 2),
    ] {
        let mut found = 0;
        for (name, text) in texts(place) {
            // The page that is written from the definitions has forms of commands.
            if name.ends_with(".rs") || name.ends_with("command-line/page.md") {
                continue;
            }
            let commands = commands_in(&name, &text);
            found += commands.len();
            for command in &commands {
                let error = error_of(command);
                wrong.extend(
                    error.map(|error| format!("{name}: {}\n{error}", command.words.join(" "))),
                );
            }
        }
        assert!(found >= at_least, "only {found} commands found in {place}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// Defaults, settings, routes and addresses

/// The help takes them from the constants, and so does the page that is written from it.
#[test]
fn the_docs_have_the_defaults_of_a_worker() {
    use rbee_contract::{DEFAULT_CONTEXT, DEFAULT_MAX_TOKENS, DEFAULT_TEMPERATURE, DEFAULT_TOP_P};
    let page = |name: &str| format!("{PAGES}/{name}/page.md");
    for (file, start, default) in [
        (page("openai-api"), "| `max_tokens`", format!(" | {DEFAULT_MAX_TOKENS} |")),
        (page("openai-api"), "| `temperature`", format!(" | {DEFAULT_TEMPERATURE} |")),
        (page("openai-api"), "| `top_p`", format!(" | {DEFAULT_TOP_P} |")),
        (page("first-model"), "A chat, prompt and answer", format!(" {DEFAULT_CONTEXT} tokens")),
        (page("hive-api"), "| `worker_spawn`", format!(" By default {DEFAULT_CONTEXT},")),
        ("crates/contract/src/hive.rs".into(), "        /// Most tokens", format!(" By default {DEFAULT_CONTEXT},")),
        ("README.md".into(), "rbee worker spawn", format!("default of {DEFAULT_CONTEXT} tokens")),
        ("bin/30_llm_worker_rbee/README.md".into(), "prompt and its", format!("default {DEFAULT_CONTEXT},")),
    ] {
        let text = read_to_string(repository().join(&file)).unwrap();
        let mut lines = text.lines().filter(|line| line.starts_with(start));
        assert!(lines.any(|line| line.contains(&default)), "{file}: {start} … {default}");
    }
}

#[test]
fn the_docs_have_the_kinds_of_files_that_are_chosen() {
    let page = read_to_string(repository().join(PAGES).join("first-model/page.md")).unwrap();
    let kinds: Vec<String> = rbee_contract::PREFERRED_QUANTS.iter().map(|kind| format!("`{kind}`")).collect();
    let (last, first) = kinds.split_last().unwrap();
    let list = format!("the first of the kinds {} and {last} that is there", first.join(", "));
    assert!(page.replace('\n', " ").contains(&list), "first-model: {list}");
}

#[test]
fn the_docs_have_the_architectures_that_are_loaded() {
    let page = read_to_string(repository().join(PAGES).join("first-model/page.md")).unwrap();
    let names: Vec<String> =
        rbee_contract::SUPPORTED_ARCHITECTURES.iter().map(|name| format!("`{name}`")).collect();
    let (last, first) = names.split_last().unwrap();
    let list = format!("GGUF files of the architectures {} and {last},", first.join(", "));
    assert!(page.replace('\n', " ").contains(&list), "first-model: {list}");
}

#[test]
fn the_docs_have_every_released_worker_and_no_other() {
    let page = read_to_string(repository().join(PAGES).join("page.md")).unwrap();
    let (_, section) = page.split_once("\n## What it runs on\n").unwrap();
    let table = section.lines().skip_while(|line| !line.starts_with("|---")).skip(1);
    let rows: Vec<&str> = table.take_while(|line| line.starts_with('|')).collect();
    let builds = rbee_contract::RELEASED_BUILDS;
    assert_eq!(rows.len(), builds.len(), "{rows:#?}");
    for (row, build) in rows.iter().zip(builds) {
        let (system, processor) = match (build.os, build.arch) {
            ("linux", arch) => ("Linux", arch),
            ("macos", "aarch64") => ("macOS", "Apple Silicon"),
            ("macos", "x86_64") => ("macOS", "Intel"),
            other => panic!("the page has no name for {other:?}"),
        };
        assert!(row.starts_with(&format!("| {system} | {processor}")), "{build:?}: {row}");
        assert!(row.contains(&format!("| `{}`", build.backend)), "{build:?}: {row}");
        let compute = build.min_compute.map(|(major, minor)| format!("capability {major}.{minor} "));
        assert_eq!(row.contains("compute capability"), compute.is_some(), "{build:?}: {row}");
        assert!(row.contains(&compute.unwrap_or_default()), "{build:?}: {row}");
        assert_eq!(row.contains("AVX2"), build.avx2, "{build:?}: {row}");
    }
}

/// The parts of a text that start with `start` and go on with letters that `goes_on` accepts
fn names<'a>(
    text: &'a str,
    start: &'a str,
    goes_on: impl Fn(char) -> bool + 'a,
) -> impl Iterator<Item = &'a str> {
    text.match_indices(start).map(move |(at, _)| {
        let rest = &text[at + start.len()..];
        &text[at..at + start.len() + rest.find(|c| !goes_on(c)).unwrap_or(rest.len())]
    })
}

#[test]
fn the_docs_have_every_setting_and_no_other() {
    let page = read_to_string(repository().join(PAGES).join("settings/page.md")).unwrap();
    let table = |daemon: &Daemon| -> BTreeSet<String> {
        let section = page
            .split(&format!("\n## The {}\n", daemon.name))
            .nth(1)
            .unwrap()
            .split("\n## ")
            .next()
            .unwrap();
        let rows = section.lines().filter_map(|line| line.strip_prefix("| `"));
        rows.map(|row| row.split('`').next().unwrap().to_string()).collect()
    };
    let all = |daemon: &Daemon| {
        daemon.settings.iter().map(|name| name.to_string()).collect::<BTreeSet<_>>()
    };
    assert_eq!(table(&HIVE), all(&HIVE));
    assert_eq!(table(&QUEEN), all(&QUEEN));

    let mut known = &all(&HIVE) | &all(&QUEEN);
    known.insert("RBEE_STATE_DIR".into());
    for (name, text) in
        [texts(PAGES), texts("README.md"), texts("ARCHITECTURE.md"), texts("deploy")].concat()
    {
        for start in ["RBEE_", "HIVE_", "QUEEN_", "HF_"] {
            for setting in names(&text, start, |c| c.is_ascii_uppercase() || c == '_') {
                let whole = known
                    .iter()
                    .any(|known| known == setting || known.ends_with(&format!("_{setting}")));
                assert!(whole, "{name}: there is no setting {setting}");
            }
        }
    }
}

#[test]
fn the_docs_have_every_route_and_no_other() {
    let sources =
        ["crates/jobs/src", "crates/daemon/src", "bin/10_queen_rbee/src", "bin/20_rbee_hive/src"]
            .map(texts)
            .concat();
    let route = |text: &str| text.trim_end_matches(['.', '/']).replace("<job_id>", "{id}");
    let served: BTreeSet<String> = sources
        .iter()
        .filter(|(name, _)| !name.ends_with("tests.rs"))
        .flat_map(|(_, text)| {
            names(text, ".route(\"/", |c| c != '"').map(|found| found[8..].to_string())
        })
        .collect();
    let mut documented = BTreeSet::new();
    for (name, text) in texts(PAGES) {
        for path in
            names(&text, "/v1/", |c| c.is_ascii_lowercase() || "/{}<>_".contains(c)).map(route)
        {
            assert!(
                served.contains(&path) || path.starts_with("/v1/jobs/job"),
                "{name}: there is no route {path}"
            );
            documented.insert(path);
        }
        documented.extend(text.contains("/health").then(|| "/health".to_string()));
    }
    assert!(served.is_subset(&documented), "not in the docs: {:?}", &served - &documented);
}

#[test]
fn every_address_of_the_docs_is_a_page() {
    let places = [
        "README.md",
        "CONTRIBUTING.md",
        "ARCHITECTURE.md",
        "install.sh",
        "deploy",
        "bin",
        ".github/workflows",
    ];
    let site =
        ["app", "components", "lib"].map(|folder| format!("frontend/apps/marketplace/{folder}"));
    let mut found = 0;
    for (name, text) in places.into_iter().chain(site.iter().map(String::as_str)).flat_map(texts) {
        for start in ["docs.rbee.stream/", "{DOCS_URL}/"] {
            for address in names(&text, start, |c| c.is_ascii_lowercase() || "-/".contains(c)) {
                let page = address[start.len()..].trim_start_matches("index");
                // llms.txt and llms-full.txt are made of the pages.
                let exists = page.starts_with("llms")
                    || repository().join(PAGES).join(page).join("page.md").exists();
                assert!(exists, "{name}: there is no page {address}");
                found += 1;
            }
        }
    }
    assert!(found >= 5, "only {found} addresses found");
}
