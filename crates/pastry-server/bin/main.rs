//! `pastry-server`: serves the pastry website and upload API.

use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use pastry_server::S3Config;
use pastry_server::ServerConfig;
use pastry_server::StorageConfig;
use pastry_server::MasterToken;
use rootcause::Report;
use rootcause::prelude::ResultExt;
use tokio::signal::unix::SignalKind;
use tokio::signal::unix::signal;
use tracing_subscriber::EnvFilter;

/// Serve the pastry website and upload API.
#[derive(Debug, Parser)]
#[command(name = "pastry-server")]
struct Args {
    /// Address to listen on.
    #[arg(long, env = "PASTRY_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,

    /// Directory that holds the SQLite database. Without --s3-bucket, file
    /// contents are kept in its `objects` subdirectory.
    #[arg(long, env = "PASTRY_DATA_DIR")]
    data_dir: PathBuf,

    /// Keep file contents and database copies in this S3 bucket.
    #[arg(long, env = "PASTRY_S3_BUCKET", requires_all = ["s3_endpoint", "s3_region", "s3_credentials_file"])]
    s3_bucket: Option<String>,

    /// S3 endpoint URL, such as https://nbg1.your-objectstorage.com.
    #[arg(long, env = "PASTRY_S3_ENDPOINT")]
    s3_endpoint: Option<String>,

    /// S3 region, such as nbg1.
    #[arg(long, env = "PASTRY_S3_REGION")]
    s3_region: Option<String>,

    /// Key prefix for every object in the bucket.
    #[arg(long, env = "PASTRY_S3_PREFIX", default_value = "pastry")]
    s3_prefix: String,

    /// File holding the S3 access key ID on its first line and the secret
    /// access key on its second.
    #[arg(long, env = "PASTRY_S3_CREDENTIALS_FILE")]
    s3_credentials_file: Option<PathBuf>,

    /// Seconds between copies of the database to object storage. A copy is
    /// made only when pastes were added since the last one.
    #[arg(long, env = "PASTRY_BACKUP_INTERVAL_SECONDS", default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
    backup_interval_seconds: u64,

    /// Largest upload accepted, in bytes.
    #[arg(long, env = "PASTRY_MAX_UPLOAD_BYTES", default_value_t = 1 << 30)]
    max_upload_bytes: usize,

    /// File holding the master token, which unlocks a browser to upload
    /// and to approve and revoke devices.
    #[arg(long, env = "PASTRY_MASTER_TOKEN_FILE")]
    master_token_file: PathBuf,

    /// ffmpeg program, which takes still frames of videos for link
    /// previews. Without it, a video's preview shows its name and size.
    #[arg(long, env = "PASTRY_FFMPEG")]
    ffmpeg: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
enum ServeError {
    #[error("could not read the master token file {path:?}")]
    TokenFile { path: PathBuf },

    #[error("the master token file {path:?} is empty")]
    EmptyToken { path: PathBuf },

    #[error("could not read the S3 credentials file {path:?}")]
    CredentialsFile { path: PathBuf },

    #[error("the S3 credentials file {path:?} must hold two lines: the access key ID and the secret access key")]
    CredentialsFormat { path: PathBuf },

    #[error("could not start the server")]
    Start,

    #[error("could not listen on {address}")]
    Listen { address: SocketAddr },

    #[error("the server stopped with an error")]
    Serve,
}

async fn run(args: Args) -> Result<(), Report<ServeError>> {
    let token_path = &args.master_token_file;
    let token_text = fs::read_to_string(token_path).context(ServeError::TokenFile { path: token_path.clone() })?;
    let master_token = MasterToken::new(&token_text).ok_or_else(|| Report::new(ServeError::EmptyToken { path: token_path.clone() }))?;

    let storage = match (args.s3_bucket, args.s3_endpoint, args.s3_region, args.s3_credentials_file) {
        (Some(bucket), Some(endpoint), Some(region), Some(credentials)) => {
            let text = fs::read_to_string(&credentials).context(ServeError::CredentialsFile { path: credentials.clone() })?;
            let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
            let [access_key_id, secret_access_key] = lines[..] else {
                return Err(Report::new(ServeError::CredentialsFormat { path: credentials }));
            };
            StorageConfig::S3(S3Config {
                endpoint,
                region,
                bucket,
                prefix: args.s3_prefix,
                access_key_id: access_key_id.to_owned(),
                secret_access_key: secret_access_key.to_owned(),
            })
        }
        // Clap requires the other S3 options whenever the bucket is given.
        _ => StorageConfig::Local { directory: args.data_dir.join("objects") },
    };

    let config = ServerConfig {
        data_dir: args.data_dir,
        storage,
        max_upload_bytes: args.max_upload_bytes,
        backup_interval: Duration::from_secs(args.backup_interval_seconds),
        master_token,
        listen: args.listen,
        ffmpeg: args.ffmpeg,
    };
    let router = pastry_server::app(config).await.context(ServeError::Start)?;

    let listener = tokio::net::TcpListener::bind(args.listen).await.context(ServeError::Listen { address: args.listen })?;
    tracing::info!(address = %args.listen, "listening");

    // Device logins are limited per client address.
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).with_graceful_shutdown(shutdown_signal()).await.context(ServeError::Serve)?;

    Ok(())
}

/// Resolves on SIGTERM, which systemd sends to stop the service, or on
/// SIGINT. The server then stops accepting connections and finishes the
/// requests in progress.
async fn shutdown_signal() {
    // Without a working signal handler the server runs until it is killed.
    let terminate = async {
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "could not listen for the terminate signal");
                std::future::pending::<()>().await;
            }
        }
    };
    let interrupt = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "could not listen for the interrupt signal");
            std::future::pending::<()>().await;
        }
    };

    tokio::select! {
        () = terminate => {}
        () = interrupt => {}
    }

    tracing::info!("stopping once the requests in progress finish");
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

#[tokio::main]
async fn main() -> ExitCode {
    // The S3 client's TLS uses ring, which rustls deprecates for lacking
    // post-quantum key exchange. The alternative, aws-lc-rs, needs a CMake
    // build of a large C library. Installing fails only when a provider is
    // already installed, which is equally good.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let filter = EnvFilter::try_from_env("PASTRY_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let args = Args::parse();
    let Err(report) = run(args).await else {
        return ExitCode::SUCCESS;
    };

    let mut messages = causes(&report).into_iter();
    if let Some(message) = messages.next() {
        tracing::error!("{message}");
    }
    for cause in messages {
        tracing::error!("  caused by: {cause}");
    }

    ExitCode::FAILURE
}
