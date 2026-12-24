//! What the app and a source tell each other. Answers are checked here once and trusted after.

mod release;
mod stream;
mod title;

pub use release::{Release, SourceFile};
pub(crate) use release::{read_file, read_files, read_releases};
pub(crate) use stream::read_stream;
pub use stream::{Progress, ProgressEvent, Quality, Stream, StreamKind, StreamReason, Subtitle};
pub(crate) use title::read_match;
pub use title::{FoundTitle, Season, Title};
