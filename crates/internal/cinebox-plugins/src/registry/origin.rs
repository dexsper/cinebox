//! What tells an answer of a plugin that is there from one of a plugin that was.

use super::code::CodeHash;

/// The installation of a plugin that gave something. It goes on with an update, and is another one after the plugin was
/// erased and installed again, with the same code too.
///
/// The default is the installation that was there when the app started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Origin(
    /// How many installations had ended since the app started when this one began, so that none has the number of
    /// another one of the same plugin.
    pub(super) u64,
);

/// The code that answers, in its installation: another one after an update too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edition {
    pub(super) code: CodeHash,

    pub(super) origin: Origin,
}
