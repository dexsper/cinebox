//! XML documents as plain objects, for feeds and TV guides.

use std::collections::BTreeMap;

use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;

use crate::MEBIBYTE;

const MAX_BYTES: usize = 8 * MEBIBYTE;
const MAX_NODES: u32 = 1_000_000;
const MAX_DEPTH: usize = 200;

/// Texts are shown to the author of the plugin.
#[derive(Debug, thiserror::Error)]
pub(super) enum XmlError {
    #[error("the document is larger than 8 MB")]
    TooBig,

    #[error("the document is nested too deeply")]
    TooDeep,

    #[error("not an XML document: {0}")]
    Malformed(#[from] roxmltree::Error),

    #[error("the document cannot be passed to the plugin")]
    Serialize(#[from] serde_json::Error),
}

#[derive(Serialize)]
struct Element<'document> {
    // With the prefix, as written.
    name: String,

    attributes: BTreeMap<String, &'document str>,

    // What is written directly inside, without the text of the children.
    text: String,

    children: Vec<Self>,
}

fn prefixed(node: Node<'_, '_>, namespace: Option<&str>, name: &str) -> String {
    match namespace.and_then(|namespace| node.lookup_prefix(namespace)) {
        Some(prefix) if !prefix.is_empty() => format!("{prefix}:{name}"),
        _ => name.to_owned(),
    }
}

fn element<'document>(node: Node<'document, '_>, depth: usize) -> Result<Element<'document>, XmlError> {
    // This function and the one that writes the JSON are recursive.
    if depth == MAX_DEPTH {
        return Err(XmlError::TooDeep);
    }

    let tag = node.tag_name();
    let attributes = node.attributes().map(|attribute| {
        let name = prefixed(node, attribute.namespace(), attribute.name());
        (name, attribute.value())
    });

    let texts = node.children().filter(Node::is_text).filter_map(|child| child.text());
    let children = node.children().filter(Node::is_element).map(|child| element(child, depth + 1));

    Ok(Element {
        name: prefixed(node, tag.namespace(), tag.name()),
        attributes: attributes.collect(),
        text: texts.collect::<String>().trim().to_owned(),
        children: children.collect::<Result<_, _>>()?,
    })
}

/// The root element as JSON.
pub(super) fn to_json(text: &str) -> Result<String, XmlError> {
    if text.len() > MAX_BYTES {
        return Err(XmlError::TooBig);
    }

    // TV guides begin with a DOCTYPE. The parser never loads what it points to and limits entities by itself.
    let options = ParsingOptions { allow_dtd: true, nodes_limit: MAX_NODES, ..ParsingOptions::default() };
    let document = Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)?;
    let root = element(document.root_element(), 0)?;

    Ok(serde_json::to_string(&root)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_become_objects() {
        let feed = "<?xml version='1.0'?><!DOCTYPE tv SYSTEM 'xmltv.dtd'>\
                    <tv xmlns:m='urn:m' a='1' m:b='2'> One <m:item>&amp;<![CDATA[<b>]]></m:item> two </tv>";
        let json: serde_json::Value = serde_json::from_str(&to_json(feed).unwrap()).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "name": "tv",
                "attributes": { "a": "1", "m:b": "2" },
                "text": "One  two",
                "children": [{ "name": "m:item", "attributes": {}, "text": "&<b>", "children": [] }],
            })
        );
    }

    #[test]
    fn broken_and_hostile_documents_are_refused() {
        let deep = ["<a>".repeat(MAX_DEPTH + 1), "</a>".repeat(MAX_DEPTH + 1)].concat();
        let bomb = "<!DOCTYPE a [<!ENTITY a '1234567890'><!ENTITY b '&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;'>\
                    <!ENTITY c '&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;'><!ENTITY d '&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;'>\
                    <!ENTITY e '&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;'>]><a>&e;</a>";

        assert!(matches!(to_json("<a>"), Err(XmlError::Malformed(_))));
        assert!(matches!(to_json(&deep), Err(XmlError::TooDeep)));
        assert!(matches!(to_json(bomb), Err(XmlError::Malformed(_))));
    }
}
