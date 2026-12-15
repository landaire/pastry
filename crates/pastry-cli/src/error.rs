use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("no server is configured. Pass --server, set PASTRY_SERVER, or set `server` in {config}")]
    NoServer { config: String },

    #[error("could not read the configuration file {path:?}")]
    ConfigRead { path: PathBuf },

    #[error("could not parse the configuration file {path:?}")]
    ConfigParse { path: PathBuf },

    #[error("invalid server URL")]
    ServerUrl,

    #[error("standard input is a terminal. Pipe data into pastry or name files to upload")]
    StdinIsTerminal,

    #[error("standard input (-) is named more than once")]
    StdinRepeated,

    #[error("--name applies to standard input, which is not being uploaded")]
    NameWithoutStdin,

    #[error("could not open {path:?}")]
    Open { path: PathBuf },

    #[error("{path:?} is not a regular file")]
    NotAFile { path: PathBuf },

    #[error("could not upload the paste")]
    Upload,

    #[error("could not tell where the configuration file belongs. Set XDG_CONFIG_HOME or HOME")]
    NoConfigPath,

    #[error("could not tell this machine's host name. Pass --name")]
    NoDeviceName,

    #[error("could not start the device login")]
    LoginStart,

    #[error("could not check the device login")]
    LoginPoll,

    #[error("the device login was denied")]
    LoginDenied,

    #[error("the device login expired before it was approved")]
    LoginExpired,

    #[error("could not write the configuration file {path:?}")]
    ConfigWrite { path: PathBuf },
}
