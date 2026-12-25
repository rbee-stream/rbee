//! The commands of `rbee`. They only read arguments and print: results to stdout, all else to stderr.

mod run;
mod text;

use clap::{Parser, Subcommand};
use rbee_contract::Backend;
use std::path::PathBuf;

pub(crate) use run::run;

/// Runs language models on your own machines. Without a command it opens the desktop app, when it has that.
#[derive(Parser)]
#[command(name = "rbee", version)]
pub(crate) struct Cli {
    /// Print the result as JSON
    #[arg(long, global = true)]
    pub(crate) json: bool,
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Show the machines of the queen, whether it reaches them, and their workers
    Status,

    /// The queen of this machine
    Queen {
        #[command(subcommand)]
        action: QueenAction,
    },

    /// The hives and the list of machines (start, stop, install, add, etc.)
    Hive {
        #[command(subcommand)]
        action: HiveAction,
    },

    /// The workers and the worker programs of a machine
    Worker {
        /// Machine to operate on, as in `rbee hive list`
        #[arg(long = "hive", default_value = "localhost", global = true)]
        hive_id: String,
        #[command(subcommand)]
        action: WorkerAction,
    },

    /// The models on a machine
    Model {
        /// Machine to operate on, as in `rbee hive list`
        #[arg(long = "hive", default_value = "localhost", global = true)]
        hive_id: String,
        #[command(subcommand)]
        action: ModelAction,
    },

    /// Let a model answer. Only the answer goes to stdout
    Infer {
        /// Machine to run inference on, as in `rbee status` (default: the queen chooses)
        #[arg(long = "hive")]
        hive_id: Option<String>,
        /// Model identifier
        #[arg(long)]
        model: String,
        /// Input prompt
        prompt: String,
        /// Maximum tokens to generate (default: the worker's, 512)
        #[arg(long)]
        max_tokens: Option<u32>,
        /// Sampling temperature, from 0 to 2 (default: the worker's, 0.7)
        #[arg(long)]
        temperature: Option<f32>,
        /// Nucleus sampling, above 0 and at most 1 (default: the worker's, 0.9)
        #[arg(long)]
        top_p: Option<f32>,
        /// Choose from so many of the most likely tokens, 0 for all (default: the worker's, 50)
        #[arg(long)]
        top_k: Option<u32>,
        /// Worker to use, as in `rbee status` (default: the queen chooses)
        #[arg(long)]
        worker_id: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum QueenAction {
    /// Start the queen in the background, or with systemd when that has a unit for it
    Start,
    /// Stop the queen
    Stop,
    /// Stop the queen and start it with the settings of now
    Restart,
    /// Print whether and where the queen runs. The exit code is 3 when it does not run
    Status,
}

#[derive(Subcommand)]
pub(crate) enum HiveAction {
    /// List the machines whose hives the queen and `rbee` use
    #[command(visible_alias = "ls")]
    List,
    /// Put a machine on that list, or change it. Its token comes from stdin, or is asked for
    Add {
        /// Name of your choice, for `--hive`
        name: String,
        /// Address of its hive, e.g. http://192.168.1.5:PORT. `rbee-hive share` prints the port
        url: String,
        /// Its name in ~/.ssh/config. A machine that is changed keeps the one it has
        #[arg(long)]
        ssh: Option<String>,
    },
    /// Take a machine off that list
    Remove { name: String },
    /// Start a hive. One on another machine is made reachable from here with a token, and put on the list
    Start {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Stop a hive
    Stop {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Stop a hive and start it with the settings of now
    Restart {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Print whether and where a hive runs. The exit code is 3 when it does not run
    Status {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Print the code with which a browser can use a hive
    PairCode {
        /// Machine on the list
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Install rbee on another machine, in the version of this program. A hive that runs there is started again
    Install {
        /// Machine on the list, or a name for ssh
        name: String,
        /// Install this rbee-hive program instead of a release
        #[arg(short, long)]
        binary: Option<PathBuf>,
        /// Also start a hive that does not run, and put the machine on the list
        #[arg(long)]
        start: bool,
    },
    /// Stop a hive, remove its program, and take the machine off the list
    Uninstall {
        /// Machine on the list, or a name for ssh
        name: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum WorkerAction {
    /// List the worker programs that the hive downloaded
    Installed,

    /// Download the worker program for a backend. A start of a worker does this too
    Install {
        /// cpu, cuda or metal
        backend: Backend,
    },

    /// Remove a worker program that the hive downloaded
    #[command(visible_alias = "rm")]
    Remove {
        /// cpu, cuda or metal
        backend: Backend,
    },

    /// Start a worker with a model
    Spawn {
        /// Model to load
        #[arg(long)]
        model: String,
        /// cpu, cuda or metal (default: the hive chooses the best one that this machine can run)
        #[arg(long)]
        worker: Option<Backend>,
        /// Number of the device among those of its backend (default: the first that can run it)
        #[arg(long)]
        device: Option<u32>,
        /// Most tokens of a prompt and its answer together. More takes more memory (default: 8192, and never more than the
        /// model was made for)
        #[arg(long)]
        context: Option<u32>,
    },

    /// List the workers that the hive started, with their state
    #[command(visible_alias = "ls")]
    List,

    /// Stop a worker, or forget one that failed
    Stop {
        /// Worker from `rbee worker list` (e.g., "cuda0-7f3a")
        worker_id: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum ModelAction {
    /// Download a model from Hugging Face
    #[command(visible_alias = "dl")]
    Download {
        /// org/repo, or org/repo:file.gguf when the repository has several files
        model: String,
    },

    /// List the models, also those that are being downloaded
    #[command(visible_alias = "ls")]
    List,

    /// Show one model
    #[command(visible_alias = "show")]
    Get {
        /// Model from `rbee model list`
        id: String,
    },

    /// Remove a model, or end its download and remove what is left of that
    #[command(visible_alias = "rm")]
    Remove {
        /// Model from `rbee model list`
        id: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;
    use clap::CommandFactory;

    fn error_of(args: &[&str]) -> ErrorKind {
        Cli::try_parse_from(args).err().unwrap_or_else(|| panic!("{args:?} is accepted")).kind()
    }

    #[test]
    fn removed_commands_are_unknown() {
        for args in [
            &["rbee", "model", "preload", "x"][..],
            &["rbee", "model", "unpreload", "x"],
            &["rbee", "hive-jobs", "worker-list"],
            &["rbee", "self-check"],
            &["rbee", "queen-check"],
            &["rbee", "queen", "install"],
            &["rbee", "queen", "uninstall"],
            &["rbee", "queen", "rebuild"],
            &["rbee", "hive", "rebuild"],
            &["rbee", "worker", "available"],
            &["rbee", "worker", "get", "llm-worker-rbee-cpu"],
        ] {
            assert_eq!(error_of(args), ErrorKind::InvalidSubcommand, "{args:?}");
        }
    }

    #[test]
    fn a_command_for_one_model_needs_its_id() {
        for action in ["download", "get", "remove", "rm"] {
            assert_eq!(error_of(&["rbee", "model", action]), ErrorKind::MissingRequiredArgument, "{action}");
        }
    }

    #[test]
    fn a_machine_and_the_form_can_be_named_before_and_after_the_action() {
        for (args, expected) in [
            (&["rbee", "model", "list"][..], ("localhost", false)),
            (&["rbee", "--json", "model", "--hive", "gpu", "list"], ("gpu", true)),
            (&["rbee", "model", "list", "--hive", "gpu", "--json"], ("gpu", true)),
            (&["rbee", "worker", "--hive", "gpu", "stop", "w"], ("gpu", false)),
            (&["rbee", "worker", "stop", "w", "--hive", "gpu"], ("gpu", false)),
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            match cli.command {
                Some(Command::Model { hive_id, .. } | Command::Worker { hive_id, .. }) => {
                    assert_eq!((hive_id.as_str(), cli.json), expected, "{args:?}");
                }
                _ => panic!("{args:?}"),
            }
        }
    }

    fn help(command: &mut clap::Command, path: &str, all: &mut String) {
        *all += &format!("# {path}\n\n{}\n", command.render_long_help());
        for command in command.get_subcommands_mut() {
            help(command, &format!("{path} {}", command.get_name()), all);
        }
    }

    /// After a change: UPDATE_BINDINGS=1 cargo test -p rbee-keeper
    #[test]
    fn the_help_is_the_one_that_was_reviewed() {
        let mut command = Cli::command().disable_help_subcommand(true);
        command.build();
        let mut all = String::new();
        help(&mut command, "rbee", &mut all);
        crate::check_file("src/cli/help.txt", &all);
    }
}
