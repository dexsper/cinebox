//! One entry of `extensions.sources`.

use super::checker::Checker;
use super::node::Object;
use crate::manifest::Source;

pub(super) fn read_source(checker: &mut Checker, source: &Object<'_>) -> Option<Source> {
    let title = checker.title(source);
    let has_required = ["match", "files", "stream"].map(|name| checker.has_required_function(source, name));
    let has_screen = checker.has_optional_function(source, "screen");
    let has_releases = checker.has_optional_function(source, "releases");

    // A plugin may show its own screen instead of our list of releases.
    if !has_screen && source.get("releases").is_none() {
        checker.report_missing(source, "releases");
    }

    if has_required.contains(&false) {
        return None;
    }

    Some(Source {
        id: source.name(),
        title: title?,
        has_releases,
        has_screen,
        has_progress: checker.has_optional_function(source, "onProgress"),
    })
}
