//! The places in the app that plugins add to. A new one gets a row in [`EXTENSION_POINTS`].

use super::checker::Checker;
use super::field::Field;
use super::node::{Node, Object};
use super::search::read_search_tab;
use super::sections::read_section;
use super::sources::read_source;
use crate::manifest::{API_VERSION, ProblemKind, SearchTab, Section, Source};

const EXTENSION_POINTS: [ExtensionPoint; 3] = [
    ExtensionPoint {
        field: Field::new("sections"),
        since: 1,
        entry_fields: &[
            Field::new("title"),
            Field::new("icon"),
            Field::new("filters"),
            Field::new("load"),
            Field::planned("screen"),
        ],
        read: |checker, entry| read_section(checker, entry).map(Extension::Section),
    },
    ExtensionPoint {
        field: Field::new("sources"),
        since: 1,
        entry_fields: &[
            Field::new("title"),
            Field::new("match"),
            Field::new("releases"),
            Field::new("files"),
            Field::new("stream"),
            Field::new("onProgress"),
            Field::planned("screen"),
        ],
        read: |checker, entry| read_source(checker, entry).map(Extension::Source),
    },
    ExtensionPoint {
        field: Field::new("search"),
        since: 1,
        entry_fields: &[Field::new("title"), Field::new("find")],
        read: |checker, entry| read_search_tab(checker, entry).map(Extension::SearchTab),
    },
];

struct ExtensionPoint {
    field: Field,

    /// The first api version that has it.
    since: u32,

    entry_fields: &'static [Field],

    read: fn(&mut Checker, &Object<'_>) -> Option<Extension>,
}

#[derive(Debug)]
enum Extension {
    Section(Section),
    Source(Source),
    SearchTab(SearchTab),
}

#[derive(Debug, Default)]
pub(super) struct Extensions {
    pub(super) sections: Vec<Section>,
    pub(super) sources: Vec<Source>,
    pub(super) search: Vec<SearchTab>,
}

impl Extensions {
    fn add(&mut self, extension: Extension) {
        match extension {
            Extension::Section(section) => self.sections.push(section),
            Extension::Source(source) => self.sources.push(source),
            Extension::SearchTab(tab) => self.search.push(tab),
        }
    }
}

pub(super) fn read_extensions(checker: &mut Checker, node: &Node<'_>) -> Extensions {
    let known = EXTENSION_POINTS.map(|point| point.field);

    let Some(written) = checker.object(node, &known) else { return Extensions::default() };

    let mut extensions = Extensions::default();

    for point in &EXTENSION_POINTS {
        let Some(entries) = written.get(point.field.name) else { continue };

        if point.since > API_VERSION {
            checker.report(&entries, ProblemKind::NeedsApi(point.since));
            continue;
        }

        for entry in checker.entries(&entries) {
            let Some(object) = checker.object(&entry, point.entry_fields) else { continue };

            if let Some(extension) = (point.read)(checker, &object) {
                extensions.add(extension);
            }
        }
    }

    extensions
}
