//! The files named on the command line, as the upload reads them.

use std::fs;
use std::fs::File;
use std::io;
use std::io::IsTerminal;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;

use ignore::WalkBuilder;
use pastry_client::UploadFile;
use pastry_core::MAX_FILES;
use rootcause::Report;
use rootcause::prelude::ResultExt;

use crate::error::CliError;
use crate::error::OpenFileError;

/// A file opened when the upload first reads it, so that a directory of many
/// files does not hold a descriptor for each. The upload drops it once read.
struct LazyFile {
    path: PathBuf,
    file: Option<File>,
}

impl Read for LazyFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let file = match &mut self.file {
            Some(file) => file,
            None => {
                let file = File::open(&self.path).map_err(|source| io::Error::new(source.kind(), OpenFileError { path: self.path.clone(), source }))?;
                self.file.insert(file)
            }
        };

        file.read(buf)
    }
}

/// The files to upload, with their total size.
pub struct Inputs {
    pub files: Vec<UploadFile>,

    /// `None` when standard input is among the files, since its size is known
    /// only once it has been read, or when the sizes add up past `u64`.
    pub size: Option<u64>,
}

/// The files to upload. `-` is standard input, and so is an empty list.
/// A directory adds the files under it.
pub fn open(paths: &[PathBuf], stdin_name: Option<String>) -> Result<Inputs, Report<CliError>> {
    let stdin_path = [PathBuf::from("-")];
    let paths = if paths.is_empty() { &stdin_path[..] } else { paths };

    let mut stdin_name = Some(stdin_name);
    let mut files = Vec::with_capacity(paths.len());
    let mut size = Some(0u64);
    for path in paths {
        if path == Path::new("-") {
            let Some(name) = stdin_name.take() else {
                return Err(Report::new(CliError::StdinRepeated));
            };
            if io::stdin().is_terminal() {
                return Err(Report::new(CliError::StdinIsTerminal));
            }

            files.push(UploadFile { name, content: Box::new(io::stdin()) });
            size = None;
            continue;
        }

        let metadata = fs::metadata(path).context(CliError::Open { path: path.clone() })?;
        if metadata.is_dir() {
            let room = MAX_FILES.saturating_sub(files.len());
            let (directory, directory_size) = directory_files(path, room)?;
            files.extend(directory);
            size = size.zip(directory_size).and_then(|(size, more)| size.checked_add(more));
            continue;
        }
        if !metadata.is_file() {
            return Err(Report::new(CliError::NotAFile { path: path.clone() }));
        }

        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        files.push(UploadFile { name, content: Box::new(LazyFile { path: path.clone(), file: None }) });
        size = size.and_then(|size| size.checked_add(metadata.len()));
    }

    if let Some(Some(_)) = stdin_name {
        return Err(Report::new(CliError::NameWithoutStdin));
    }

    // The server would refuse the paste only after receiving the files.
    if files.len() > MAX_FILES {
        return Err(Report::new(CliError::TooManyFiles { limit: MAX_FILES }));
    }

    Ok(Inputs { files, size })
}

/// The regular files under a directory, named by their path from the
/// directory's parent, so that the paste shows the directory itself, and
/// their total size if it fits in `u64`. Hidden files and files that
/// `.gitignore` or `.ignore` files exclude are left out. The walk stops once
/// it finds more than `room` files.
fn directory_files(path: &Path, room: usize) -> Result<(Vec<UploadFile>, Option<u64>), Report<CliError>> {
    let absolute = fs::canonicalize(path).context(CliError::Open { path: path.to_owned() })?;
    // The name as typed, else the real one for paths such as `.` and `..`.
    let Some(root) = path.file_name().or_else(|| absolute.file_name()) else {
        return Err(Report::new(CliError::UnnamedDirectory { path: path.to_owned() }));
    };
    let root = root.to_string_lossy();

    // The real path also walks a directory named through a symbolic link.
    // `.gitignore` files apply outside Git repositories too, as jj applies them.
    let walk = WalkBuilder::new(&absolute).require_git(false).sort_by_file_name(|left, right| left.cmp(right)).build();

    let mut files = Vec::new();
    let mut size = Some(0u64);
    let mut readme = None;
    for entry in walk {
        let entry = entry.context(CliError::Walk { path: path.to_owned() })?;
        if !entry.file_type().is_some_and(|file_type| file_type.is_file()) {
            continue;
        }
        if files.len() == room {
            return Err(Report::new(CliError::TooManyFiles { limit: MAX_FILES }));
        }
        let length = entry.metadata().context(CliError::Walk { path: path.to_owned() })?.len();
        size = size.and_then(|size| size.checked_add(length));

        let relative = entry.path().strip_prefix(&absolute).expect("the walk yields paths under its root");
        let names: Vec<_> = relative.components().map(|component| component.as_os_str().to_string_lossy()).collect();
        if readme.is_none() && names.len() == 1 && names[0].to_ascii_lowercase().starts_with("readme") {
            readme = Some(files.len());
        }

        let name = format!("{root}/{}", names.join("/"));
        files.push(UploadFile { name: Some(name), content: Box::new(LazyFile { path: entry.into_path(), file: None }) });
    }

    // A paste opens on its first file, which for a directory is best its README.
    if let Some(index) = readme {
        let file = files.remove(index);
        files.insert(0, file);
    }

    if files.is_empty() {
        return Err(Report::new(CliError::EmptyDirectory { path: path.to_owned() }));
    }

    Ok((files, size))
}
