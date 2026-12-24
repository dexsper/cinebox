//! Which fields a manifest may have, what goes in them, and what to say when something else is there.

mod checker;
mod choice;
mod extensions;
mod field;
mod node;
mod search;
mod sections;
mod settings;
mod sources;
mod suggestion;

use super::tree::Tree;
use super::{API_VERSION, Manifest, PluginId, Problem, ProblemKind, Setting};
use checker::Checker;
use extensions::read_extensions;
use field::Field;
use node::{Node, Object};
use settings::read_setting;

pub(crate) use sections::read_computed_filters;

const ROOT_FIELDS: [Field; 7] = [
    Field::new("id"),
    Field::new("name"),
    Field::new("version"),
    Field::new("api"),
    Field::new("hosts"),
    Field::new("settings"),
    Field::new("extensions"),
];

fn check_id(checker: &mut Checker, root: &Object<'_>, id: &PluginId) {
    let Some(written) = checker.required(root, "id") else { return };

    if written.text() != Some(id.as_str()) {
        let reason = format!("it is {id} in the text of the plugin");
        checker.report(&written, ProblemKind::Invalid { reason });
    }
}

fn check_api(checker: &mut Checker, root: &Object<'_>) {
    let Some(written) = checker.required(root, "api") else { return };

    let is_known = (1..=API_VERSION).any(|version| *written.value == Tree::Number(f64::from(version)));

    if !is_known {
        let reason = "it differs from the text of the plugin".to_owned();
        checker.report(&written, ProblemKind::Invalid { reason });
    }
}

fn read_settings(checker: &mut Checker, node: &Node<'_>) -> Vec<Setting> {
    checker.entries(node).iter().filter_map(|entry| read_setting(checker, entry)).collect()
}

fn read_root(checker: &mut Checker, tree: &Tree, id: &PluginId) -> Option<Manifest> {
    let root = checker.object(&Node::root(tree), &ROOT_FIELDS)?;
    check_id(checker, &root, id);
    check_api(checker, &root);

    let name = checker.required(&root, "name").and_then(|node| checker.text(&node));
    let version = checker.required(&root, "version").and_then(|node| checker.version(&node));
    let hosts = root.get("hosts").map(|node| checker.list(&node, Checker::host)).unwrap_or_default();
    let settings = root.get("settings").map(|node| read_settings(checker, &node)).unwrap_or_default();

    let name = name?;
    let version = version?;
    let extensions = root.get("extensions").map(|node| read_extensions(checker, &node)).unwrap_or_default();

    Some(Manifest {
        id: id.clone(),
        name,
        version,
        hosts,
        settings,
        sections: extensions.sections,
        sources: extensions.sources,
        search: extensions.search,
        warnings: Vec::new(),
    })
}

/// Check what the plugin's code evaluated to. `id` is the one read from its text, and both must agree.
///
/// # Errors
///
/// Everything that is wrong at once. What does not stop the plugin from working goes to [`Manifest::warnings`].
pub(crate) fn read(tree: &Tree, id: &PluginId) -> Result<Manifest, Vec<Problem>> {
    let mut checker = Checker::default();
    let manifest = read_root(&mut checker, tree, id);

    let is_fatal = |problem: &Problem| problem.kind.is_fatal();
    let (errors, warnings): (Vec<_>, Vec<_>) = checker.problems.into_iter().partition(is_fatal);

    match manifest {
        Some(manifest) if errors.is_empty() => Ok(Manifest { warnings, ..manifest }),
        _ => Err(errors),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Filters;

    const FUNCTION_JSON: &str = r#""\u0000function""#;

    fn read_json(json: &str) -> Result<Manifest, Vec<Problem>> {
        let tree: Tree = serde_json::from_str(&json.replace("FN", FUNCTION_JSON)).unwrap();

        read(&tree, &PluginId::parse("com.example.tv").unwrap())
    }

    fn with_fields(fields: &str) -> Result<Manifest, Vec<Problem>> {
        read_json(&format!(r#"{{"id":"com.example.tv","api":1,"name":"TV","version":"1.0.0",{fields}}}"#))
    }

    fn messages(problems: &[Problem]) -> Vec<String> {
        problems.iter().map(Problem::to_string).collect()
    }

    #[test]
    fn a_full_manifest_is_read_in_the_authors_order() {
        let fields = r#""hosts":["api.example.com","*.cdn.example.com"],
            "settings":{
                "token":{"type":"secret","title":"Token"},
                "quality":{"type":"select","title":"Quality","options":[{"id":"hd","title":{"en":"HD","ru":"ХД"}}]},
                "login":{"type":"action","title":"Log in","run":FN}
            },
            "extensions":{
                "sections":{
                    "z":{"title":"Channels","icon":"live_tv","load":FN,"filters":FN},
                    "a":{"title":"Best","load":FN,"filters":[{"id":"g","title":"Genre","options":[]}]}
                },
                "sources":{"hd":{"title":"HD","match":FN,"releases":FN,"files":FN,"stream":FN,"onProgress":FN}},
                "search":{"all":{"title":"Channels","find":FN}}
            }"#;

        let manifest = with_fields(fields).unwrap();

        let keys: Vec<&str> = manifest.settings.iter().map(|setting| setting.key.as_str()).collect();
        let sections: Vec<&str> = manifest.sections.iter().map(|section| section.id.as_str()).collect();

        assert_eq!(keys, ["token", "quality", "login"]);
        assert_eq!(sections, ["z", "a"]);
        assert_eq!(manifest.sections[0].filters, Filters::Computed);
        assert!(manifest.sources[0].has_progress && manifest.sources[0].has_releases);
        assert_eq!(manifest.search[0].id, "all");
        assert_eq!(manifest.warnings, []);
    }

    #[test]
    fn a_typo_gives_a_hint() {
        let fields = r#""hots":[],"extensions":{"sectoins":{},"sources":{"hd":{"titel":"HD","match":FN,"files":FN}}}"#;

        let problems = with_fields(fields).unwrap_err();

        assert_eq!(
            messages(&problems),
            [
                "unknown field `hots`, did you mean `hosts`?",
                "unknown field `extensions.sectoins`, did you mean `sections`?",
                "unknown field `extensions.sources.hd.titel`, did you mean `title`?",
                "`extensions.sources.hd.title` is missing",
                "`extensions.sources.hd.stream` is missing",
                "`extensions.sources.hd.releases` is missing",
            ]
        );
    }

    #[test]
    fn what_a_newer_version_may_add_is_only_a_warning() {
        let fields = r#""homepage":"x","extensions":{"sections":{"a":{"title":"A","load":FN,"screen":FN}}}"#;

        let manifest = with_fields(fields).unwrap();

        assert!(manifest.sections[0].has_screen);
        assert_eq!(
            messages(&manifest.warnings),
            ["unknown field `homepage`", "`extensions.sections.a.screen` is not supported yet"]
        );
    }

    #[test]
    fn only_the_first_problems_of_each_sort_are_told() {
        let unknown: Vec<String> = (0..1_000).map(|number| format!(r#""{number}":1"#)).collect();
        let unknown = unknown.join(",");
        let hosts = vec!["1"; 1_000].join(",");

        assert_eq!(with_fields(&unknown).unwrap().warnings.len(), 50);
        assert_eq!(with_fields(&format!(r#"{unknown},"hosts":[{hosts}]"#)).unwrap_err().len(), 50);
    }

    #[test]
    fn wrong_values_are_told_apart() {
        let fields = r#""hosts":["https://a.com",1],
            "settings":{"a":{"type":"number","title":"A"},"b":{"type":"text","title":"B","run":FN},"c":{"title":"C"}}"#;

        let problems = with_fields(fields).unwrap_err();

        assert_eq!(
            messages(&problems),
            [
                "`hosts.0`: \"https://a.com\" is not a host name; write it without a scheme, port or path",
                "`hosts.1` must be a host name",
                "`settings.a.type` must be \"text\", \"secret\", \"url\", \"toggle\", \"select\" or \"action\"",
                "`settings.c.type` is missing",
            ]
        );
    }

    #[test]
    fn what_the_id_tells_apart_must_have_different_ones() {
        let fields = r#""settings":{"quality":{"type":"select","title":"Quality","options":OPTIONS}},
            "extensions":{"sections":{"a":{"title":"A","load":FN,"filters":[
                {"id":"g","title":"Genre","options":OPTIONS},{"id":"g","title":"Country","options":[]}
            ]}}}"#;
        let options = r#"[{"id":"1","title":"A"},{"id":"1","title":"B"}]"#;

        let problems = with_fields(&fields.replace("OPTIONS", options)).unwrap_err();

        assert_eq!(
            messages(&problems),
            [
                "`settings.quality.options.1.id`: another entry has the same `id`",
                "`extensions.sections.a.filters.0.options.1.id`: another entry has the same `id`",
                "`extensions.sections.a.filters.1.id`: another entry has the same `id`",
            ]
        );
    }

    #[test]
    fn the_id_must_be_the_one_in_the_text() {
        let problems = read_json(r#"{"id":"com.other.tv","api":1,"name":"TV","version":"1.0"}"#).unwrap_err();

        assert_eq!(
            messages(&problems),
            ["`id`: it is com.example.tv in the text of the plugin", "`version` must be a version such as 1.2.0"]
        );
    }
}
