//! Upload progress, drawn on standard error once an upload has taken long
//! enough to notice.

use std::io;
use std::io::Read;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::thread;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use pastry_client::UploadFile;

/// Bytes the upload has read from its files so far.
#[derive(Clone, Default)]
pub struct Sent(Arc<AtomicU64>);

impl Sent {
    fn add(&self, count: usize) {
        self.0.fetch_add(count as u64, Ordering::Relaxed);
    }

    fn bytes(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// A line on standard error that shows how much of the upload is sent. It
/// is cleared when dropped.
pub struct ProgressBar {
    stop: Sender<()>,
    drawer: Option<JoinHandle<()>>,
}

impl ProgressBar {
    pub fn start(sent: Sent, total: Option<u64>) -> Self {
        let (stop, stopped) = mpsc::channel();
        let drawer = thread::spawn(move || draw(&sent, total, &stopped));

        Self { stop, drawer: Some(drawer) }
    }
}

impl Drop for ProgressBar {
    fn drop(&mut self) {
        // Both fail only when the drawing thread has already ended.
        let _ = self.stop.send(());
        if let Some(drawer) = self.drawer.take() {
            let _ = drawer.join();
        }
    }
}

/// A file whose reads are added to [`Sent`].
struct Counted {
    content: Box<dyn Read>,
    sent: Sent,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.content.read(buf)?;
        self.sent.add(count);

        Ok(count)
    }
}

/// The files, with their reads added to `sent`.
pub fn count(files: Vec<UploadFile>, sent: &Sent) -> Vec<UploadFile> {
    files
        .into_iter()
        .map(|file| UploadFile { name: file.name, content: Box::new(Counted { content: file.content, sent: sent.clone() }) })
        .collect()
}

fn draw(sent: &Sent, total: Option<u64>, stopped: &Receiver<()>) {
    // An upload that ends before the delay never shows a bar.
    const DELAY: Duration = Duration::from_millis(500);
    const INTERVAL: Duration = Duration::from_millis(100);

    let started = Instant::now();
    if stopped.recv_timeout(DELAY) != Err(RecvTimeoutError::Timeout) {
        return;
    }

    // Failing to write to standard error is not worth failing the upload.
    // `\r` returns to the start of the line and ESC [K clears the rest of it.
    let mut stderr = io::stderr();
    loop {
        let line = progress_line(sent.bytes(), total, started.elapsed());
        let _ = write!(stderr, "\r{line}\x1b[K");
        let _ = stderr.flush();

        if stopped.recv_timeout(INTERVAL) != Err(RecvTimeoutError::Timeout) {
            break;
        }
    }

    let _ = write!(stderr, "\r\x1b[K");
    let _ = stderr.flush();
}

fn progress_line(sent: u64, total: Option<u64>, elapsed: Duration) -> String {
    const BAR_WIDTH: u64 = 20;

    let seconds = elapsed.as_secs_f64();
    let rate = if seconds > 0.0 { (sent as f64 / seconds) as u64 } else { 0 };

    match total {
        // Every byte is read, but the last of them may still be on its way
        // to the server, which then stores the paste.
        Some(total) if sent == total => {
            let bar = "#".repeat(BAR_WIDTH as usize);
            format!("[{bar}] 100%  {} read, finishing", format_bytes(total))
        }
        Some(total) if sent < total => {
            // In u128, the products cannot overflow.
            let filled = (u128::from(sent) * u128::from(BAR_WIDTH) / u128::from(total)) as u64;
            let percent = u128::from(sent) * 100 / u128::from(total);
            let bar = "#".repeat(filled as usize) + &"-".repeat((BAR_WIDTH - filled) as usize);
            format!("[{bar}] {percent:>3}%  {} of {}  {}/s", format_bytes(sent), format_bytes(total), format_bytes(rate))
        }
        // Unknown, or a file grew after its size was read.
        Some(_) | None => format!("{} read  {}/s", format_bytes(sent), format_bytes(rate)),
    }
}

fn format_bytes(count: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];

    if count < 1024 {
        return format!("{count} B");
    }

    let mut value = count as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_progress_lines() {
        let mib = 1024 * 1024;
        let cases = [
            (0, Some(317 * mib), Duration::from_millis(500)),
            (152 * mib, Some(317 * mib), Duration::from_secs(12)),
            (317 * mib, Some(317 * mib), Duration::from_secs(25)),
            (0, Some(0), Duration::from_secs(1)),
            (900, None, Duration::from_secs(2)),
            (5 * 1024 * mib, None, Duration::from_secs(300)),
            (400 * mib, Some(317 * mib), Duration::from_secs(30)),
            (u64::MAX - 1, Some(u64::MAX), Duration::from_secs(1)),
        ];

        let lines: Vec<String> = cases.into_iter().map(|(sent, total, elapsed)| progress_line(sent, total, elapsed)).collect();

        insta::assert_snapshot!(lines.join("\n"));
    }
}
