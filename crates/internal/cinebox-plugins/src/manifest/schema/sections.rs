//! One entry of `extensions.sections`.

use super::checker::Checker;
use super::choice::read_choice;
use super::field::Field;
use super::node::{Node, Object};
use crate::manifest::tree::Tree;
use crate::manifest::{Filter, Filters, Section};

const FILTER_FIELDS: [Field; 3] = [Field::new("id"), Field::new("title"), Field::new("options")];

fn read_filter(checker: &mut Checker, node: &Node<'_>) -> Option<Filter> {
    let filter = checker.object(node, &FILTER_FIELDS)?;
    let id = checker.required(&filter, "id").and_then(|id| checker.name(&id));
    let title = checker.title(&filter);
    let options = checker.required(&filter, "options").map(|options| checker.list(&options, read_choice));

    Some(Filter { id: id?, title: title?, options: options? })
}

fn read_filters(checker: &mut Checker, node: &Node<'_>) -> Filters {
    if *node.value == Tree::Function {
        return Filters::Computed;
    }

    Filters::Fixed(checker.list(node, read_filter))
}

pub(super) fn read_section(checker: &mut Checker, section: &Object<'_>) -> Option<Section> {
    let title = checker.title(section);
    let has_load = checker.has_required_function(section, "load");
    let icon = section.get("icon").and_then(|node| checker.icon(&node));
    let filters = section.get("filters").map(|node| read_filters(checker, &node)).unwrap_or_default();

    if !has_load {
        return None;
    }

    Some(Section {
        id: section.name(),
        title: title?,
        icon,
        filters,
        has_screen: checker.has_optional_function(section, "screen"),
    })
}
