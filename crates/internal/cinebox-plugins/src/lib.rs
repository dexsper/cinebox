//! JavaScript plugins for Cinebox: compile, check, run and keep them up to date.
//!
//! [`Registry`] is the way in. It installs plugins from a link or a file, keeps what the user agreed to, and runs each
//! plugin in a JavaScript engine of its own, on its own thread, with limits on time and memory. A plugin reaches only
//! the sites the user agreed to and the servers the user typed into its settings.
//!
//! Nothing here draws or knows the app: the app shows what [`Registry::installed`] says and turns what
//! [`Registry::call`] answers into its own screens.

mod answer;
mod bundle;
mod compile;
mod host;
mod manifest;
mod package;
mod registry;
mod runtime;
mod section;
mod source;
mod store;
#[cfg(test)]
mod test_folder;

pub use bundle::BuildError;
pub use compile::{CompileError, Location};
pub use host::web::FetchError;
pub use manifest::{
    Choice, Filter, Filters, HostPattern, HostPatternError, InvalidPluginId, Language, Manifest, ManifestError,
    PluginId, Problem, ProblemKind, SearchTab, Section, Setting, SettingKind, Source, Text,
};
pub use package::{MAX_ARCHIVE_BYTES, PackageError};
pub use registry::{
    Candidate, CardMark, FileKey, ImageError, InstallSource, Installed, ListedCard, LookError, MAX_PARALLEL_IMAGES,
    OldData, Origin, Position, RecordsError, RefusedUpdate, Registry, RegistryError, Relation, ReleaseKey,
    SettingError, SettingValue, Update, UpdateCheck, WatchedCard,
};
pub use runtime::{Call, CallError, Failure, StopReason, Target};
pub use section::{
    Card, CardId, CardPlay, CardShape, CardShelf, PictureHash, Poster, SectionContent, SectionId, SectionPage,
    SectionRequest, TitleKind,
};
pub use source::{
    FoundTitle, Progress, ProgressEvent, Quality, Release, Season, SourceFile, Stream, StreamKind, StreamReason,
    Subtitle, Title,
};
pub use store::{SourceId, StoreError};

const MEBIBYTE: usize = 1_024 * 1_024;
