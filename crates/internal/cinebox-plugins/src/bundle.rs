//! The code of a plugin: its files, what they compile to, and how they find each other.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::MEBIBYTE;
use crate::compile::{self, CompileError, Module, SourceFile};
use crate::manifest::{ManifestError, PluginId, source};
use crate::package::{Files, PackageError};

/// The module every plugin imports the app from.
pub(crate) const API_MODULE: &str = "cinebox";

const FORMAT: u32 = 1;
const MAX_FILES: usize = 200;
const MAX_TOTAL_BYTES: usize = 8 * MEBIBYTE;

/// Why the files of a plugin do not make a program.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BuildError {
    #[error(transparent)]
    Package(#[from] PackageError),

    #[error(transparent)]
    Compile(#[from] CompileError),

    #[error(transparent)]
    Manifest(#[from] ManifestError),

    #[error("{from} imports {specifier:?}, which is not there")]
    NotFound { from: String, specifier: String },

    #[error("{from} imports {specifier:?}; only \"cinebox\" and the plugin's own files can be imported")]
    Foreign { from: String, specifier: String },

    #[error("the plugin has more than {MAX_FILES} files or is larger than {} MB", MAX_TOTAL_BYTES / MEBIBYTE)]
    TooBig,
}

/// Everything needed to run a plugin, as it is stored on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Bundle {
    /// The `FORMAT` this bundle was compiled with. Another one means that it is compiled again.
    format: u32,

    /// Tells whether the compiled code is still what the compiler gave. [`Self::hash`] covers only the sources.
    compiled_hash: String,

    entry: String,

    files: BTreeMap<String, File>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct File {
    source: String,
    module: Module,
}

/// An import as written in the file `from`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Import<'text> {
    pub(crate) from: &'text str,
    pub(crate) specifier: &'text str,
}

#[derive(Debug)]
struct PendingImport {
    from: String,
    specifier: String,
    candidates: Vec<String>,
}

impl Bundle {
    /// Compile `entry` and everything it imports. Also gives the plugin's id, read from the text.
    pub(crate) async fn build(entry: String, files: &Files) -> Result<(Self, PluginId), BuildError> {
        let mut built: BTreeMap<String, File> = BTreeMap::new();
        let mut total_bytes = 0;
        let index = PendingImport { from: entry.clone(), specifier: entry.clone(), candidates: vec![entry.clone()] };
        let mut queue = vec![index];

        while let Some(import) = queue.pop() {
            if import.candidates.iter().any(|path| built.contains_key(path)) {
                continue;
            }

            let Some((path, text)) = files.read(&import.candidates).await? else {
                return Err(BuildError::NotFound { from: import.from, specifier: import.specifier });
            };

            total_bytes += text.len();

            if built.len() == MAX_FILES || total_bytes > MAX_TOTAL_BYTES {
                return Err(BuildError::TooBig);
            }

            let file = File::compile(&path, text).await?;
            queue.extend(file.imports(&path)?);
            built.insert(path, file);
        }

        let bundle = Self { format: FORMAT, compiled_hash: hash_of_compiled(&built), entry, files: built };
        let id = bundle.read_head().await?;

        Ok((bundle, id))
    }

    async fn read_head(&self) -> Result<PluginId, BuildError> {
        let entry = self.entry.clone();
        let text = self.entry_source().to_owned();
        let head = compile::on_deep_stack(move || source::read_head(SourceFile { path: &entry, text: &text })).await?;

        Ok(head?)
    }

    /// Whether the compiled code comes from this version of the app and is not damaged. Reads all of it.
    pub(crate) fn is_fresh(&self) -> bool {
        // `FORMAT` grows whenever the compiler gives other code for the same source.
        self.format == FORMAT && self.compiled_hash == hash_of_compiled(&self.files)
    }

    /// The same bundle, compiled again from its sources.
    pub(crate) async fn refreshed(self) -> Result<Self, BuildError> {
        let sources = self.files.into_iter().map(|(path, file)| (path, file.source)).collect();
        let (bundle, _) = Self::build(self.entry, &Files::Unpacked(sources)).await?;

        Ok(bundle)
    }

    /// Names the code on disk: the same files give the same hash.
    pub(crate) fn hash(&self) -> String {
        let names_and_sources = self.files.iter().flat_map(|(path, file)| [path.as_str(), file.source.as_str()]);

        hash_of([self.entry.as_str()].into_iter().chain(names_and_sources))
    }

    pub(crate) fn entry(&self) -> &str {
        &self.entry
    }

    pub(crate) fn entry_source(&self) -> &str {
        self.files.get(&self.entry).map_or("", |file| &file.source)
    }

    pub(crate) fn code(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(|file| file.module.code.as_str())
    }

    pub(crate) fn source_map(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(|file| file.module.map.as_str())
    }

    /// The file of the plugin that `import` leads to.
    pub(crate) fn resolve(&self, import: Import<'_>) -> Option<String> {
        import.candidates()?.into_iter().find(|path| self.files.contains_key(path))
    }
}

impl File {
    async fn compile(path: &str, source: String) -> Result<Self, CompileError> {
        let path = path.to_owned();
        let compiled = compile::on_deep_stack(move || {
            let module = compile::compile(SourceFile { path: &path, text: &source })?;

            Ok(Self { source, module })
        });

        compiled.await?
    }

    fn imports(&self, path: &str) -> Result<Vec<PendingImport>, BuildError> {
        let specifiers = self.module.imports.iter().filter(|specifier| *specifier != API_MODULE);

        specifiers.map(|specifier| Import { from: path, specifier }.to_pending()).collect()
    }
}

impl Import<'_> {
    fn to_pending(self) -> Result<PendingImport, BuildError> {
        let (from, specifier) = (self.from.to_owned(), self.specifier.to_owned());

        let Some(candidates) = self.candidates() else { return Err(BuildError::Foreign { from, specifier }) };

        Ok(PendingImport { from, specifier, candidates })
    }

    fn candidates(self) -> Option<Vec<String>> {
        let path = self.path()?;

        // The first candidate that exists is taken, so the likeliest one leads.
        let candidates = match path.rsplit_once('.') {
            Some((_, "ts" | "mjs")) => vec![path],
            // TypeScript projects import `./a.js` and mean `./a.ts`.
            Some((stem, "js")) => vec![path.clone(), format!("{stem}.ts")],
            _ => [".ts", ".js", "/index.ts", "/index.js"].map(|suffix| format!("{path}{suffix}")).to_vec(),
        };

        Some(candidates)
    }

    fn path(self) -> Option<String> {
        if !self.specifier.starts_with("./") && !self.specifier.starts_with("../") {
            return None;
        }

        let mut parts: Vec<&str> = self.from.split('/').collect();
        parts.pop();

        for part in self.specifier.split('/') {
            match part {
                "." => {}
                ".." => drop(parts.pop()?),
                _ if is_file_name(part) => parts.push(part),
                _ => return None,
            }
        }

        let path = parts.join("/");

        (!path.is_empty()).then_some(path)
    }
}

fn hash_of<'text>(texts: impl IntoIterator<Item = &'text str>) -> String {
    let mut hasher = Sha256::new();

    // Lengths keep `a` + `bc` apart from `ab` + `c`.
    for text in texts {
        hasher.update((text.len() as u64).to_le_bytes());
        hasher.update(text);
    }

    let hash = hasher.finalize();
    let digits = hash.iter().flat_map(|byte| [byte >> 4, byte & 0xf]);

    digits.filter_map(|digit| char::from_digit(u32::from(digit), 16)).collect()
}

fn hash_of_compiled(files: &BTreeMap<String, File>) -> String {
    hash_of(files.values().flat_map(|file| [file.module.code.as_str(), file.module.map.as_str()]))
}

/// Whether `name` is an ordinary name in a url and on every file system.
pub(crate) fn is_file_name(name: &str) -> bool {
    let is_odd = |letter: char| letter.is_control() || "\\/:*?\"<>|#%".contains(letter);

    !name.is_empty() && name != "." && name != ".." && !name.contains(is_odd)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONE_INDEX: &str = "definePlugin({ id: 'com.example.tv', api: 1 });";
    const INDEX: &str = "import { definePlugin } from 'cinebox';\nimport { a } from './lib/a.js';\n\
                         export default definePlugin({ id: 'com.example.tv', api: 1, a });";

    async fn build(sources: &[(&str, &str)]) -> Result<(Bundle, PluginId), BuildError> {
        let files = sources.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect();

        Bundle::build("index.ts".to_owned(), &Files::Unpacked(files)).await
    }

    #[tokio::test]
    async fn imported_files_are_found_and_compiled() {
        let lib = "import type { T } from './missing';\nimport b from '../b';\nexport const a: T = b;";
        let sources = [("index.ts", INDEX), ("lib/a.ts", lib), ("b/index.js", "export default 1;"), ("c.ts", "?")];

        let (bundle, id) = build(&sources).await.unwrap();
        let in_index = Import { from: "index.ts", specifier: "./lib/a.js" };
        let in_lib = Import { from: "lib/a.ts", specifier: "../b" };

        assert_eq!(id.as_str(), "com.example.tv");
        assert_eq!(bundle.resolve(in_index).as_deref(), Some("lib/a.ts"));
        assert_eq!(bundle.resolve(in_lib).as_deref(), Some("b/index.js"));
        assert!(bundle.code("lib/a.ts").is_some() && bundle.code("c.ts").is_none());
    }

    #[tokio::test]
    async fn imports_stay_inside_the_plugin() {
        let outside = ["../a", "./../../a", "/a", "lodash", "https://example.com/a.js", "./a?b", "./..\\a", "./", ".."];

        for specifier in outside {
            let index = format!("import {specifier:?};");
            let error = build(&[("index.ts", &index), ("a.ts", "")]).await.unwrap_err();

            assert!(matches!(error, BuildError::Foreign { .. }), "{specifier} {error}");
        }
    }

    #[tokio::test]
    async fn a_missing_import_is_reported() {
        assert!(matches!(build(&[("index.ts", INDEX)]).await, Err(BuildError::NotFound { .. })));
    }

    /// Builds a plugin out of an `index` and `count` other files with `text` in each.
    async fn build_many(count: usize, text: &str) -> Result<(Bundle, PluginId), BuildError> {
        let names: Vec<String> = (0..count).map(|number| format!("{number}.ts")).collect();
        let mut index = LONE_INDEX.to_owned();

        for name in &names {
            index.extend(["\nimport './", name, "';"]);
        }

        let others = names.iter().map(|name| (name.as_str(), text));
        let sources: Vec<(&str, &str)> = [("index.ts", index.as_str())].into_iter().chain(others).collect();

        build(&sources).await
    }

    #[tokio::test]
    async fn a_plugin_of_too_many_files_is_refused() {
        assert!(build_many(MAX_FILES - 1, "").await.is_ok());
        assert!(matches!(build_many(MAX_FILES, "").await, Err(BuildError::TooBig)));
    }

    #[tokio::test]
    async fn files_that_are_too_big_together_are_refused() {
        let text = " ".repeat(MEBIBYTE);

        assert!(build_many(MAX_TOTAL_BYTES / MEBIBYTE - 1, &text).await.is_ok());
        assert!(matches!(build_many(MAX_TOTAL_BYTES / MEBIBYTE, &text).await, Err(BuildError::TooBig)));
    }

    #[tokio::test]
    async fn the_hash_follows_the_sources() {
        let hash = async |text: &str| build(&[("index.ts", text)]).await.unwrap().0.hash();

        assert_eq!(hash(LONE_INDEX).await, hash(LONE_INDEX).await);
        assert_ne!(hash(LONE_INDEX).await, hash(&format!("{LONE_INDEX}\n")).await);
        assert_eq!(hash(LONE_INDEX).await.len(), 64);
    }

    #[tokio::test]
    async fn a_bundle_of_another_format_is_compiled_again() {
        let (mut bundle, _) = build(&[("index.ts", LONE_INDEX)]).await.unwrap();
        let hash = bundle.hash();
        bundle.format = 0;
        bundle.files.get_mut("index.ts").unwrap().module.code.clear();
        bundle.compiled_hash = hash_of_compiled(&bundle.files);

        assert!(!bundle.is_fresh());

        let refreshed = bundle.refreshed().await.unwrap();

        assert!(refreshed.is_fresh());

        assert!(refreshed.code("index.ts").unwrap().contains("definePlugin"));
        assert_eq!(refreshed.hash(), hash);
    }

    #[tokio::test]
    async fn damage_to_the_compiled_code_is_noticed() {
        let (bundle, _) = build(&[("index.ts", LONE_INDEX)]).await.unwrap();
        let mut damaged = bundle.clone();
        damaged.files.get_mut("index.ts").unwrap().module.code.push('0');

        assert_eq!(damaged.hash(), bundle.hash());
        assert_eq!((bundle.is_fresh(), damaged.is_fresh()), (true, false));
    }
}
