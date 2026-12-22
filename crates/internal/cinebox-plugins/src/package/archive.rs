//! Reads the sources of a plugin out of a `.zip`. Nothing is written to disk under names from the archive.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};

use zip::ZipArchive;

use super::{Files, MAX_SOURCE_BYTES, Package, PackageError, is_source, source_text};
use crate::MEBIBYTE;

const SIGNATURE: &[u8] = b"PK\x03\x04";
const INDEX_NAMES: [&str; 3] = ["index.ts", "index.js", "index.mjs"];
const MAX_ENTRIES: usize = 5_000;
const MAX_UNPACKED_BYTES: usize = 16 * MEBIBYTE;

struct Index {
    /// Ends with a slash, unless it is the top one, which is empty.
    folder: String,

    name: &'static str,
}

pub(super) fn is_archive(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

fn is_outside(path: &str) -> bool {
    path.starts_with('/') || path.contains(':') || path.split('/').any(|part| part == "..")
}

fn is_own_script(path: &str) -> bool {
    is_source(path) && !path.split('/').any(|part| part == "node_modules")
}

fn read_entry(entry: impl Read) -> Result<Vec<u8>, PackageError> {
    // An archive may declare a false size. One byte over the limit is enough for `source_text` to refuse the file.
    let limit = (MAX_SOURCE_BYTES + 1) as u64;
    let mut contents = Vec::new();
    entry.take(limit).read_to_end(&mut contents).map_err(PackageError::Unpack)?;

    Ok(contents)
}

fn read_scripts(bytes: &[u8]) -> Result<BTreeMap<String, String>, PackageError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(PackageError::Archive)?;

    if archive.len() > MAX_ENTRIES {
        return Err(PackageError::TooBig);
    }

    let mut scripts = BTreeMap::new();
    let mut unpacked_bytes = 0;

    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(PackageError::Archive)?;
        let path = entry.name().map_err(PackageError::Archive)?.replace('\\', "/");

        if is_outside(&path) {
            return Err(PackageError::Escapes(path));
        }

        if !entry.is_file() || !is_own_script(&path) {
            continue;
        }

        let contents = read_entry(entry)?;
        unpacked_bytes += contents.len();

        if unpacked_bytes > MAX_UNPACKED_BYTES {
            return Err(PackageError::TooBig);
        }

        let text = source_text(&path, &contents)?;
        scripts.insert(path, text);
    }

    Ok(scripts)
}

fn find_index(scripts: &BTreeMap<String, String>) -> Option<Index> {
    let names: BTreeSet<&str> = scripts.keys().filter_map(|path| Some(path.split_once('/')?.0)).collect();
    let mut folders = [String::new()].into_iter().chain(names.into_iter().map(|name| format!("{name}/")));

    folders.find_map(|folder| {
        let name = INDEX_NAMES.into_iter().find(|name| scripts.contains_key(&format!("{folder}{name}")))?;

        Some(Index { folder, name })
    })
}

/// Take every script, and find the `index` at the top or in a folder at the top, as in archives made by GitHub.
pub(super) fn unpack(bytes: &[u8]) -> Result<Package, PackageError> {
    let scripts = read_scripts(bytes)?;
    let index = find_index(&scripts).ok_or(PackageError::NoIndex)?;

    let own = scripts.into_iter().filter_map(|(path, text)| Some((path.strip_prefix(&index.folder)?.to_owned(), text)));

    Ok(Package { entry: index.name.to_owned(), files: Files::Unpacked(own.collect()) })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));

        for (path, text) in files {
            writer.start_file(*path, SimpleFileOptions::default()).unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }

        writer.finish().unwrap().into_inner()
    }

    async fn read(package: &Package, path: &str) -> Option<String> {
        package.files.read(&[path.to_owned()]).await.unwrap().map(|(_, text)| text)
    }

    #[tokio::test]
    async fn the_index_may_be_in_a_folder() {
        let files = [
            ("tv-main/README.md", "hello"),
            ("tv-main/index.ts", "index"),
            ("tv-main/lib/a.ts", "a"),
            ("tv-main/types.d.ts", "types"),
            ("tv-main/node_modules/b/index.js", "b"),
        ];

        let package = unpack(&archive(&files)).unwrap();

        assert_eq!(package.entry, "index.ts");
        assert_eq!(read(&package, "index.ts").await.as_deref(), Some("index"));
        assert_eq!(read(&package, "lib/a.ts").await.as_deref(), Some("a"));
        assert_eq!(read(&package, "types.d.ts").await, None);
        assert_eq!(read(&package, "node_modules/b/index.js").await, None);
    }

    #[test]
    fn a_path_out_of_the_folder_is_refused() {
        for path in ["../index.ts", "a/../../index.ts", "/index.ts", "C:/index.ts", "..\\index.ts", "../readme.md"] {
            let error = unpack(&archive(&[("index.ts", ""), (path, "")])).err();

            assert!(matches!(error, Some(PackageError::Escapes(_))), "{path} {error:?}");
        }
    }

    #[test]
    fn a_file_that_unpacks_to_too_much_is_refused() {
        let text = " ".repeat(MAX_SOURCE_BYTES + 1);

        assert!(matches!(unpack(&archive(&[("index.ts", &text)])), Err(PackageError::TooBig)));
    }

    #[test]
    fn files_that_together_unpack_to_too_much_are_refused() {
        let text = " ".repeat(MAX_SOURCE_BYTES);
        let allowed = MAX_UNPACKED_BYTES / MAX_SOURCE_BYTES;
        let names: Vec<String> = (0..=allowed).map(|index| format!("{index}.ts")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), text.as_str())).collect();

        assert!(matches!(unpack(&archive(&files)), Err(PackageError::TooBig)));
    }

    #[test]
    fn an_archive_with_too_many_entries_is_refused() {
        let unpack_with = |count: usize| {
            let names: Vec<String> = (0..count).map(|number| format!("{number}.txt")).collect();
            let others = names.iter().map(|name| (name.as_str(), ""));
            let files: Vec<(&str, &str)> = [("index.ts", "")].into_iter().chain(others).collect();

            unpack(&archive(&files))
        };

        assert!(unpack_with(MAX_ENTRIES - 1).is_ok());
        assert!(matches!(unpack_with(MAX_ENTRIES), Err(PackageError::TooBig)));
    }

    #[test]
    fn an_archive_without_an_index_is_refused() {
        assert!(matches!(unpack(&archive(&[("a/b/index.ts", "")])), Err(PackageError::NoIndex)));
    }

    #[test]
    fn a_damaged_archive_is_refused() {
        assert!(matches!(unpack(b"PK\x03\x04"), Err(PackageError::Archive(_))));
    }
}
