//! Where the files of a plugin come from: a link to its `index`, or a `.zip`.

mod archive;
mod download;

use std::collections::BTreeMap;
use std::io;

use cinebox_net::GuardedError;
use url::Url;

use crate::MEBIBYTE;
use crate::bundle::is_file_name;
pub(crate) use download::Downloader;
use download::Remote;

const MAX_SOURCE_BYTES: usize = MEBIBYTE;
/// No plugin that installs is larger, so there is no need to read more of a file than this.
pub const MAX_ARCHIVE_BYTES: usize = 10 * MEBIBYTE;

/// Why the files of a plugin cannot be read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PackageError {
    #[error("plugins are installed over https only")]
    NotHttps,

    #[error("cannot download the plugin")]
    Download(#[source] GuardedError),

    #[error("the server answered {status} for {file}")]
    Status { status: u16, file: String },

    #[error("the server redirects too many times")]
    TooManyRedirects,

    #[error("the server is too slow")]
    TimedOut,

    #[error("the plugin is larger than allowed")]
    TooBig,

    #[error("this is neither a .ts or .js file nor a .zip archive")]
    NotAPlugin,

    #[error("{0} is not a text in UTF-8")]
    NotText(String),

    #[error("the archive is damaged")]
    Archive(#[source] zip::result::ZipError),

    #[error("the archive cannot be read")]
    Unpack(#[source] io::Error),

    #[error("the archive has a file outside its folder: {0:?}")]
    Escapes(String),

    #[error("the archive has no index.ts or index.js")]
    NoIndex,
}

/// The files of a plugin, by path from its folder.
pub(crate) enum Files {
    Unpacked(BTreeMap<String, String>),
    Remote(Remote),
}

/// A plugin that is found but not built yet.
pub(crate) struct Package {
    /// Path of the `index` among `files`.
    pub(crate) entry: String,

    pub(crate) files: Files,
}

impl Files {
    /// The first of `paths` that exists, with its text.
    pub(crate) async fn read(&self, paths: &[String]) -> Result<Option<(String, String)>, PackageError> {
        match self {
            Self::Unpacked(files) => {
                let found = paths.iter().find_map(|path| files.get_key_value(path));

                Ok(found.map(|(path, text)| (path.clone(), text.clone())))
            }
            Self::Remote(remote) => remote.read(paths).await,
        }
    }
}

impl Package {
    /// A file the user picked: an archive, or an `index` that imports nothing but the app.
    pub(crate) fn from_file(name: &str, bytes: &[u8]) -> Result<Self, PackageError> {
        if archive::is_archive(bytes) {
            return archive::unpack(bytes);
        }

        let entry = entry_name(name).ok_or(PackageError::NotAPlugin)?;
        let text = source_text(&entry, bytes)?;

        Ok(Self { files: Files::Unpacked(BTreeMap::from([(entry.clone(), text)])), entry })
    }

    /// What `url` leads to. Files the `index` imports are downloaded later, as the imports are found.
    pub(crate) async fn from_link(downloader: &Downloader, url: &Url) -> Result<Self, PackageError> {
        let answer = downloader.get(url, MAX_ARCHIVE_BYTES).await?;

        if archive::is_archive(&answer.bytes) {
            return archive::unpack(&answer.bytes);
        }

        let entry = entry_name(download::file_name(&answer.url)).ok_or(PackageError::NotAPlugin)?;
        let text = source_text(&entry, &answer.bytes)?;
        let remote = Remote { downloader: downloader.clone(), index_url: answer.url, index: entry.clone(), text };

        Ok(Self { entry, files: Files::Remote(remote) })
    }
}

fn is_source(path: &str) -> bool {
    let is_declaration = path.ends_with(".d.ts");

    !is_declaration && [".ts", ".js", ".mjs"].iter().any(|extension| path.ends_with(extension))
}

fn entry_name(name: &str) -> Option<String> {
    let is_script = is_source(name) && is_file_name(name);

    is_script.then(|| name.to_owned())
}

fn source_text(file: &str, bytes: &[u8]) -> Result<String, PackageError> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(PackageError::TooBig);
    }

    let text = str::from_utf8(bytes).map_err(|_| PackageError::NotText(file.to_owned()))?;

    Ok(text.strip_prefix('\u{feff}').unwrap_or(text).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scripts_are_taken_as_an_index() {
        assert!(Package::from_file("plugin.js", b"1").is_ok());
        assert!(matches!(Package::from_file("plugin.html", b"<html>"), Err(PackageError::NotAPlugin)));
    }

    #[test]
    fn a_script_must_be_utf8() {
        assert!(matches!(Package::from_file("plugin.ts", b"\xff\xfe"), Err(PackageError::NotText(_))));
    }

    #[test]
    fn a_script_that_is_too_big_is_refused() {
        let big = vec![b' '; MAX_SOURCE_BYTES + 1];

        assert!(matches!(Package::from_file("plugin.ts", &big), Err(PackageError::TooBig)));
    }

    #[test]
    fn a_byte_order_mark_is_dropped() {
        assert_eq!(source_text("index.ts", "\u{feff}a".as_bytes()).unwrap(), "a");
    }
}
