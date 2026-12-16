use std::cmp::Ordering;

use crate::paste::Directory;
use crate::paste::FileName;
use crate::paste::FileRecord;

/// One line of a paste's file tree.
#[derive(Debug, PartialEq, Eq)]
pub struct TreeRow<'a> {
    /// Number of directories above the entry.
    pub depth: usize,
    pub entry: TreeEntry<'a>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TreeEntry<'a> {
    Directory(&'a str),

    /// Index of the file in the paste.
    File(usize),
}

/// The lines of a file tree, from top to bottom. Within a directory,
/// subdirectories come before files, and each is in name order.
pub fn rows(files: &[FileRecord]) -> Vec<TreeRow<'_>> {
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by(|&left, &right| tree_order(&files[left], &files[right]).then(left.cmp(&right)));

    // A directory gets a line where the first file in it appears, which is
    // where its path stops matching the previous file's.
    let mut rows = Vec::new();
    let mut previous: Vec<&str> = Vec::new();
    for index in order {
        let directories: Vec<&str> = files[index].directory.iter().flat_map(Directory::names).collect();
        let shared = previous.iter().zip(&directories).take_while(|(left, right)| left == right).count();

        for (depth, name) in directories.iter().enumerate().skip(shared) {
            rows.push(TreeRow { depth, entry: TreeEntry::Directory(name) });
        }
        rows.push(TreeRow { depth: directories.len(), entry: TreeEntry::File(index) });

        previous = directories;
    }

    rows
}

/// Compares two files by path, with each directory's subdirectories before
/// its files.
fn tree_order(left: &FileRecord, right: &FileRecord) -> Ordering {
    tree_path(left).cmp(tree_path(right))
}

/// A file's path for ordering. A directory name is (false, name) and the file
/// name is (true, name), so that at any depth a directory comes first.
fn tree_path(file: &FileRecord) -> impl Iterator<Item = (bool, &str)> {
    let directories = file.directory.iter().flat_map(Directory::names).map(|name| (false, name));
    let name = file.name.as_ref().map_or("", FileName::as_str);

    directories.chain([(true, name)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paste::ByteSize;
    use crate::paste::MediaType;
    use crate::paste::ObjectName;

    fn file(path: &str) -> FileRecord {
        FileRecord {
            directory: Directory::parse(path),
            name: FileName::parse(path),
            media_type: MediaType::new("text/plain"),
            size: ByteSize::new(0),
            object: ObjectName::generate().unwrap(),
            language: None,
        }
    }

    #[test]
    fn arranges_files_by_directory() {
        let files: Vec<FileRecord> =
            ["README.md", "src/main.rs", "src/bin/tool.rs", "docs/guide.md", "src/lib.rs", "Cargo.toml", "src/bin/other.rs", "docs/api/index.md"]
                .into_iter()
                .map(file)
                .collect();

        let lines: Vec<String> = rows(&files)
            .into_iter()
            .map(|row| {
                let indent = "  ".repeat(row.depth);
                match row.entry {
                    TreeEntry::Directory(name) => format!("{indent}{name}/"),
                    TreeEntry::File(index) => format!("{indent}{} [{index}]", files[index].name.as_ref().unwrap()),
                }
            })
            .collect();

        insta::assert_snapshot!(lines.join("\n"));
    }
}
