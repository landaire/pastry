use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use rootcause::Report;
use rootcause::prelude::ResultExt;
use serde::Deserialize;
use serde::Serialize;

use crate::error::CliError;

/// Settings read from `config.toml`. Command line options and environment
/// variables take precedence.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigFile {
    pub server: Option<String>,

    /// This machine's device token, from `pastry login`.
    pub token: Option<String>,
}

impl ConfigFile {
    /// `$XDG_CONFIG_HOME/pastry/config.toml`, or `~/.config/pastry/config.toml`.
    pub fn path() -> Option<PathBuf> {
        let base = match env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
            Some(base) => PathBuf::from(base),
            None => PathBuf::from(env::var_os("HOME")?).join(".config"),
        };

        Some(base.join("pastry").join("config.toml"))
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    /// Reads the file at `path`. A missing file is an empty configuration.
    pub fn load(path: &Path) -> Result<Self, Report<CliError>> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result.context(CliError::ConfigRead { path: path.to_owned() })?,
        };

        Self::parse(&text).context(CliError::ConfigParse { path: path.to_owned() })
    }

    /// Writes the file readable only by its owner, since it holds a token.
    pub fn save(&self, path: &Path) -> Result<(), Report<CliError>> {
        let failed = || CliError::ConfigWrite { path: path.to_owned() };

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context_with(failed)?;
        }

        // `ConfigFile` holds only strings, which TOML can always represent.
        let text = toml::to_string(self).expect("strings serialize to TOML");

        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path).context_with(failed)?;

        // The mode above applies only to a new file, so an existing one is
        // restricted before the token is written.
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600)).context_with(failed)?;

        io::Write::write_all(&mut file, text.as_bytes()).context_with(failed)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_configuration_files() {
        let inputs = [
            "server = \"https://paste.example.com\"\ntoken = \"secret\"\n",
            "server = \"https://paste.example.com\"\n",
            "",
            "sever = \"https://paste.example.com\"\n",
        ];

        let results: Vec<String> = inputs
            .iter()
            .map(|input| match ConfigFile::parse(input) {
                Ok(config) => format!("{input:?}\n{config:?}"),
                Err(error) => format!("{input:?}\nerror: {}", error.message()),
            })
            .collect();

        insta::assert_snapshot!(results.join("\n\n"));
    }
}
