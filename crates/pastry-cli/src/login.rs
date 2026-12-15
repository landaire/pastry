use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Instant;

use pastry_client::Client;
use pastry_client::ServerUrl;
use pastry_core::DevicePollResponse;
use rootcause::Report;
use rootcause::prelude::ResultExt;

use crate::config::ConfigFile;
use crate::error::CliError;

/// Asks the server for a device token, waits for a person to approve it in a
/// browser, and saves the server and token to the configuration file.
pub fn run(server: ServerUrl, name: Option<String>, config_path: &Path) -> Result<(), Report<CliError>> {
    let name = match name {
        Some(name) => name,
        None => host_name().ok_or_else(|| Report::new(CliError::NoDeviceName))?,
    };

    let client = Client::new(server.clone(), None);
    let login = client.start_device_login(&name).context(CliError::LoginStart)?;

    eprintln!("Open {} in a browser unlocked with the master token.", login.verification_url);
    eprintln!("Approve \"{name}\" if the page shows the code {}.", login.user_code);

    let deadline = Instant::now() + login.expires_in;
    let token = loop {
        if Instant::now() >= deadline {
            return Err(Report::new(CliError::LoginExpired));
        }
        thread::sleep(login.poll_interval);

        match client.poll_device_login(&login).context(CliError::LoginPoll)? {
            DevicePollResponse::Pending => continue,
            DevicePollResponse::Approved { token } => break token,
            DevicePollResponse::Denied => return Err(Report::new(CliError::LoginDenied)),
            DevicePollResponse::Expired => return Err(Report::new(CliError::LoginExpired)),
        }
    };

    let mut config = ConfigFile::load(config_path)?;
    config.server = Some(server.to_string());
    config.token = Some(token);
    config.save(config_path)?;

    eprintln!("Approved. Saved this machine's token to {}.", config_path.display());

    Ok(())
}

/// This machine's host name, from the kernel or the `hostname` program.
fn host_name() -> Option<String> {
    let from_kernel = fs::read_to_string("/proc/sys/kernel/hostname").ok();
    let from_program = || {
        let output = Command::new("hostname").output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };

    from_kernel.or_else(from_program).map(|name| name.trim().to_owned()).filter(|name| !name.is_empty())
}
