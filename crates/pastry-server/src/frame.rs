//! Still frames of videos for link previews, taken with ffmpeg.

use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::Ipv6Addr;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::card;
use crate::error::FrameError;

/// Takes frames from videos that this server serves, by pointing ffmpeg at
/// the server's own address for the raw file.
pub struct FrameGrabber {
    ffmpeg: PathBuf,

    /// This server on the loopback interface, such as `http://127.0.0.1:8080`.
    origin: String,

    /// One ffmpeg at a time, so that link previews cannot crowd out pages.
    running: Semaphore,
}

impl FrameGrabber {
    pub fn new(ffmpeg: PathBuf, listen: SocketAddr) -> Self {
        let address = match listen.ip() {
            IpAddr::V4(address) if address.is_unspecified() => SocketAddr::new(Ipv4Addr::LOCALHOST.into(), listen.port()),
            IpAddr::V6(address) if address.is_unspecified() => SocketAddr::new(Ipv6Addr::LOCALHOST.into(), listen.port()),
            _ => listen,
        };

        Self { ffmpeg, origin: format!("http://{address}"), running: Semaphore::new(1) }
    }

    /// A JPEG of a frame of the video at `raw_path`, at most as wide as a
    /// card. The frame is one second in, past a fade from black, or the first
    /// frame of a shorter video.
    pub async fn grab(&self, raw_path: &str) -> Result<Vec<u8>, FrameError> {
        let _permit = self.running.acquire().await.expect("the semaphore is never closed");

        match self.frame_at(raw_path, "1").await {
            // ffmpeg fails when the video ends before the frame.
            Err(FrameError::Failed { .. } | FrameError::NoFrame) => self.frame_at(raw_path, "0").await,
            taken => taken,
        }
    }

    async fn frame_at(&self, raw_path: &str, seconds: &str) -> Result<Vec<u8>, FrameError> {
        const TIMEOUT: Duration = Duration::from_secs(15);

        // The address holds a private paste's secret. It goes to ffmpeg on
        // standard input, in a concat script, because other processes can
        // read a process's arguments.
        let script = format!("ffconcat version 1.0\nfile '{}{raw_path}'\n", self.origin);
        // Fits the frame in a square as wide as a card, so that a very tall
        // video cannot make a very large image.
        let scale = format!("scale='min({0},iw)':'min({0},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2", card::WIDTH);
        let mut child = Command::new(&self.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-protocol_whitelist", "pipe,http,tcp", "-f", "concat", "-safe", "0", "-i", "pipe:0"])
            .args(["-ss", seconds, "-frames:v", "1", "-vf", &scale, "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "3", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(FrameError::Start)?;

        let mut stdin = child.stdin.take().expect("standard input is piped");
        stdin.write_all(script.as_bytes()).await.map_err(FrameError::Script)?;
        drop(stdin);

        let output = tokio::time::timeout(TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| FrameError::Timeout { limit: TIMEOUT })?
            .map_err(FrameError::Wait)?;
        if !output.status.success() {
            return Err(FrameError::Failed { status: output.status });
        }
        if output.stdout.is_empty() {
            return Err(FrameError::NoFrame);
        }

        Ok(output.stdout)
    }
}
