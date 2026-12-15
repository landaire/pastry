//! `pastry`: uploads files or standard input to a pastry server and prints
//! the paste's URL.

mod config;
mod error;
mod login;

use std::fs::File;
use std::io;
use std::io::IsTerminal;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;
use pastry_client::Client;
use pastry_client::NewPaste;
use pastry_client::ServerUrl;
use pastry_client::UploadFile;
use pastry_client::DeviceToken;
use pastry_core::Visibility;
use rootcause::Report;
use rootcause::prelude::ResultExt;

use crate::config::ConfigFile;
use crate::error::CliError;

/// Upload files or standard input to a pastry server and print the paste URL.
///
/// Several files make one paste with a tab for each file. Pastes are private
/// unless --public is given. Run `pastry login` once to let this machine
/// upload. To upload a file named `login`, write `./login`.
#[derive(Debug, Parser)]
#[command(name = "pastry", args_conflicts_with_subcommands = true)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    #[command(flatten)]
    paste: PasteArgs,

    /// Server URL. Overrides `server` in the configuration file.
    #[arg(long, env = "PASTRY_SERVER", global = true)]
    server: Option<String>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Ask the server to let this machine upload. Approve the request in a
    /// browser unlocked with the master token, and the machine's token is
    /// saved to the configuration file.
    Login {
        /// Name shown when approving and in the list of devices. Defaults
        /// to the host name.
        #[arg(long)]
        name: Option<String>,
    },
}

#[derive(Debug, clap::Args)]
struct PasteArgs {
    /// Files to upload. `-` reads standard input, which is also read when no
    /// files are named.
    files: Vec<PathBuf>,

    /// Number the paste sequentially (P<number>) and list it on the front page.
    #[arg(long)]
    public: bool,

    #[arg(short, long)]
    title: Option<String>,

    /// Highlighting language for every text file, such as `rust` or `py`.
    /// By default it is detected from file names and contents.
    #[arg(short, long)]
    lang: Option<String>,

    /// File name for standard input, such as `notes.md`.
    #[arg(short, long)]
    name: Option<String>,

    /// Device token. Overrides `token` in the configuration file.
    #[arg(long, env = "PASTRY_TOKEN", hide_env_values = true)]
    token: Option<String>,
}

fn run(args: Args) -> Result<(), Report<CliError>> {
    let config_path = ConfigFile::path();
    let config = match &config_path {
        Some(path) => ConfigFile::load(path)?,
        None => ConfigFile::default(),
    };

    let Some(server) = args.server.or(config.server.clone()) else {
        let config = match &config_path {
            Some(path) => path.display().to_string(),
            None => "$XDG_CONFIG_HOME/pastry/config.toml".to_owned(),
        };
        return Err(Report::new(CliError::NoServer { config }));
    };
    let server: ServerUrl = server.parse().context(CliError::ServerUrl)?;

    if let Some(Command::Login { name }) = args.command {
        let Some(config_path) = config_path else {
            return Err(Report::new(CliError::NoConfigPath));
        };
        return login::run(server, name, &config_path);
    }

    let paste_args = args.paste;
    let token = paste_args.token.or(config.token).map(DeviceToken::new);
    let files = open_inputs(&paste_args.files, paste_args.name)?;

    let paste = NewPaste {
        title: paste_args.title,
        visibility: if paste_args.public { Visibility::Public } else { Visibility::Private },
        language: paste_args.lang,
        files,
    };
    let client = Client::new(server, token);
    let id = client.create(paste).context(CliError::Upload)?;

    println!("{}", client.server().paste_url(id));

    Ok(())
}

fn open_inputs(paths: &[PathBuf], stdin_name: Option<String>) -> Result<Vec<UploadFile>, Report<CliError>> {
    let stdin_path = [PathBuf::from("-")];
    let paths = if paths.is_empty() { &stdin_path[..] } else { paths };

    let mut stdin_name = Some(stdin_name);
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        if path == Path::new("-") {
            let Some(name) = stdin_name.take() else {
                return Err(Report::new(CliError::StdinRepeated));
            };
            if io::stdin().is_terminal() {
                return Err(Report::new(CliError::StdinIsTerminal));
            }

            files.push(UploadFile { name, content: Box::new(io::stdin()) });
            continue;
        }

        let file = File::open(path).context(CliError::Open { path: path.clone() })?;
        let metadata = file.metadata().context(CliError::Open { path: path.clone() })?;
        if !metadata.is_file() {
            return Err(Report::new(CliError::NotAFile { path: path.clone() }));
        }

        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        files.push(UploadFile { name, content: Box::new(file) });
    }

    if let Some(Some(_)) = stdin_name {
        return Err(Report::new(CliError::NameWithoutStdin));
    }

    Ok(files)
}

/// Messages of every report in the tree and of each one's error sources.
fn causes<C: ?Sized>(report: &Report<C>) -> Vec<String> {
    let mut messages = Vec::new();
    for node in report.iter_reports() {
        messages.push(node.format_current_context().to_string());
        let mut source = node.current_context_error_source();
        while let Some(error) = source {
            messages.push(error.to_string());
            source = error.source();
        }
    }

    messages
}

fn main() -> ExitCode {
    let args = Args::parse();

    let Err(report) = run(args) else {
        return ExitCode::SUCCESS;
    };

    let mut messages = causes(&report).into_iter();
    if let Some(message) = messages.next() {
        eprintln!("pastry: {message}");
    }
    for cause in messages {
        eprintln!("  caused by: {cause}");
    }

    ExitCode::FAILURE
}
