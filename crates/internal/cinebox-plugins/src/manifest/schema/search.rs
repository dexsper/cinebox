//! One entry of `extensions.search`.

use super::checker::Checker;
use super::node::Object;
use crate::manifest::SearchTab;

pub(super) fn read_search_tab(checker: &mut Checker, tab: &Object<'_>) -> Option<SearchTab> {
    let title = checker.title(tab);

    if !checker.has_required_function(tab, "find") {
        return None;
    }

    Some(SearchTab { id: tab.name(), title: title? })
}
