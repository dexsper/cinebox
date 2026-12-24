//! Reads typed values out of a manifest and remembers everything that did not fit.

use std::collections::HashSet;
use std::fmt;

use semver::Version;

use super::field::{Field, complaint};
use super::node::{Node, Object};
use crate::manifest::tree::Tree;
use crate::manifest::{HostPattern, Language, Problem, ProblemKind, Text};

const MAX_TEXT_CHARS: usize = 200;
const MAX_NAME_CHARS: usize = 64;

/// Of each sort, fatal or not. The author fixes the first ones first.
const MAX_PROBLEMS: usize = 50;

const LANGUAGE_FIELDS: [Field; 3] = [
    Field::new(Language::English.code()),
    Field::new(Language::Russian.code()),
    Field::new(Language::Ukrainian.code()),
];

/// When a method answers `None`, the reason is among `problems`.
#[derive(Debug, Default)]
pub(super) struct Checker {
    pub(super) problems: Vec<Problem>,
}

impl Checker {
    pub(super) fn report(&mut self, node: &Node<'_>, kind: ProblemKind) {
        let alike = self.problems.iter().filter(|problem| problem.kind.is_fatal() == kind.is_fatal());

        if alike.count() < MAX_PROBLEMS {
            self.problems.push(Problem { path: node.path.clone(), kind, at: None });
        }
    }

    pub(super) fn report_missing(&mut self, object: &Object<'_>, name: &str) {
        self.report(&object.node.child(name, object.node.value), ProblemKind::Missing);
    }

    /// Fields that are not among the `known` ones are reported, and the object is still given.
    pub(super) fn object<'tree>(&mut self, node: &Node<'tree>, known: &[Field]) -> Option<Object<'tree>> {
        let Tree::Object(fields) = node.value else {
            self.report(node, ProblemKind::wrong("an object"));
            return None;
        };

        for (name, value) in fields {
            if let Some(kind) = complaint(name, known) {
                self.report(&node.child(name, value), kind);
            }
        }

        Some(Object { node: node.clone() })
    }

    /// Values of an object whose keys the author chooses.
    pub(super) fn entries<'tree>(&mut self, node: &Node<'tree>) -> Vec<Node<'tree>> {
        let Tree::Object(fields) = node.value else {
            self.report(node, ProblemKind::wrong("an object"));
            return Vec::new();
        };

        for (name, value) in fields {
            if !is_name(name) {
                let reason = "the name is empty or too long".to_owned();
                self.report(&node.child(name, value), ProblemKind::Invalid { reason });
            }
        }

        fields.iter().map(|(name, value)| node.child(name, value)).collect()
    }

    /// Items `read` answers `None` for are left out.
    pub(super) fn list<'tree, T>(
        &mut self,
        node: &Node<'tree>,
        mut read: impl FnMut(&mut Self, &Node<'tree>) -> Option<T>,
    ) -> Vec<T> {
        let Tree::List(items) = node.value else {
            self.report(node, ProblemKind::wrong("an array"));
            return Vec::new();
        };

        let nodes = items.iter().enumerate().map(|(index, item)| node.child(&index.to_string(), item));

        nodes.filter_map(|item| read(self, &item)).collect()
    }

    /// As [`Self::list`], for items that the `id` tells apart.
    pub(super) fn list_by_id<'tree, T>(
        &mut self,
        node: &Node<'tree>,
        read: impl Fn(&mut Self, &Node<'tree>) -> Option<T>,
    ) -> Vec<T> {
        let mut known = HashSet::new();

        self.list(node, |checker, item| {
            let repeated = item.field("id").filter(|id| id.text().is_some_and(|text| !known.insert(text)));

            if let Some(id) = repeated {
                let reason = "another entry has the same `id`".to_owned();
                checker.report(&id, ProblemKind::Invalid { reason });
            }

            read(checker, item)
        })
    }

    pub(super) fn required<'tree>(&mut self, object: &Object<'tree>, name: &str) -> Option<Node<'tree>> {
        let found = object.get(name);

        if found.is_none() {
            self.report_missing(object, name);
        }

        found
    }

    pub(super) fn has_required_function(&mut self, object: &Object<'_>, name: &str) -> bool {
        self.required(object, name).is_some_and(|node| self.is_function(&node))
    }

    /// A field that holds something else is reported, a missing one is not.
    pub(super) fn has_optional_function(&mut self, object: &Object<'_>, name: &str) -> bool {
        object.get(name).is_some_and(|node| self.is_function(&node))
    }

    fn is_function(&mut self, node: &Node<'_>) -> bool {
        let is_function = *node.value == Tree::Function;

        if !is_function {
            self.report(node, ProblemKind::wrong("a function"));
        }

        is_function
    }

    pub(super) fn title(&mut self, object: &Object<'_>) -> Option<Text> {
        self.required(object, "title").and_then(|node| self.text(&node))
    }

    pub(super) fn text(&mut self, node: &Node<'_>) -> Option<Text> {
        if matches!(node.value, Tree::Object(_)) {
            return self.translated_text(node);
        }

        self.line(node).map(Text::Same)
    }

    fn translated_text(&mut self, node: &Node<'_>) -> Option<Text> {
        let languages = self.object(node, &LANGUAGE_FIELDS)?;
        let mut translation = |language: Language| self.line(&languages.get(language.code())?);
        let en = translation(Language::English);
        let ru = translation(Language::Russian);
        let uk = translation(Language::Ukrainian);

        if en.is_none() && ru.is_none() && uk.is_none() {
            self.report(node, ProblemKind::wrong("a text in at least one of en, ru, uk"));
            return None;
        }

        Some(Text::Translated { en, ru, uk })
    }

    fn line(&mut self, node: &Node<'_>) -> Option<String> {
        let is_line = |text: &str| !text.trim().is_empty() && text.chars().count() <= MAX_TEXT_CHARS;

        self.text_matching(node, format_args!("a text of 1 to {MAX_TEXT_CHARS} characters"), is_line)
    }

    pub(super) fn name(&mut self, node: &Node<'_>) -> Option<String> {
        self.text_matching(node, format_args!("a text of 1 to {MAX_NAME_CHARS} characters"), is_name)
    }

    pub(super) fn icon(&mut self, node: &Node<'_>) -> Option<String> {
        let is_icon_char = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
        let is_icon = |text: &str| is_name(text) && text.bytes().all(is_icon_char);

        self.text_matching(node, format_args!("the name of a Material icon, such as live_tv"), is_icon)
    }

    fn text_matching(
        &mut self,
        node: &Node<'_>,
        expected: fmt::Arguments<'_>,
        is_valid: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let found = node.text().filter(|text| is_valid(text));

        if found.is_none() {
            self.report(node, ProblemKind::Wrong { expected: expected.to_string() });
        }

        found.map(str::to_owned)
    }

    pub(super) fn version(&mut self, node: &Node<'_>) -> Option<Version> {
        // The parser's own error is dropped: an example of a version tells the author more.
        let parsed = node.text().and_then(|text| Version::parse(text).ok());

        if parsed.is_none() {
            self.report(node, ProblemKind::wrong("a version such as 1.2.0"));
        }

        parsed
    }

    pub(super) fn host(&mut self, node: &Node<'_>) -> Option<HostPattern> {
        let Some(text) = node.text() else {
            self.report(node, ProblemKind::wrong("a host name"));
            return None;
        };

        match HostPattern::parse(text) {
            Ok(host) => Some(host),
            Err(error) => {
                self.report(node, ProblemKind::Invalid { reason: error.to_string() });
                None
            }
        }
    }
}

fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MAX_NAME_CHARS
}
