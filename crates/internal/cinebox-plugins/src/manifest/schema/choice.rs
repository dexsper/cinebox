//! `{ id, title }`: an option of a select setting or of a section filter.

use super::checker::Checker;
use super::field::Field;
use super::node::Node;
use crate::manifest::Choice;

const CHOICE_FIELDS: [Field; 2] = [Field::new("id"), Field::new("title")];

pub(super) fn read_choice(checker: &mut Checker, node: &Node<'_>) -> Option<Choice> {
    let choice = checker.object(node, &CHOICE_FIELDS)?;
    let id = checker.required(&choice, "id").and_then(|id| checker.name(&id));
    let title = checker.title(&choice);

    Some(Choice { id: id?, title: title? })
}
