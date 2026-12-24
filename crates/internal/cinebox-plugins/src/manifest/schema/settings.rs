//! One entry of `settings`.

use super::checker::Checker;
use super::choice::read_choice;
use super::field::Field;
use super::node::{Node, Object};
use crate::manifest::tree::Tree;
use crate::manifest::{ProblemKind, Setting, SettingKind};

const SETTING_TYPES: &str = r#""text", "secret", "url", "toggle", "select" or "action""#;
const PLAIN_FIELDS: [Field; 2] = [Field::new("type"), Field::new("title")];
const SELECT_FIELDS: [Field; 3] = [Field::new("type"), Field::new("title"), Field::new("options")];
const ACTION_FIELDS: [Field; 3] = [Field::new("type"), Field::new("title"), Field::new("run")];

#[derive(Debug, Clone, Copy)]
enum SettingType {
    Text,
    Secret,
    Url,
    Toggle,
    Select,
    Action,
}

impl SettingType {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "text" => Some(Self::Text),
            "secret" => Some(Self::Secret),
            "url" => Some(Self::Url),
            "toggle" => Some(Self::Toggle),
            "select" => Some(Self::Select),
            "action" => Some(Self::Action),
            _ => None,
        }
    }

    const fn fields(self) -> &'static [Field] {
        match self {
            Self::Text | Self::Secret | Self::Url | Self::Toggle => &PLAIN_FIELDS,
            Self::Select => &SELECT_FIELDS,
            Self::Action => &ACTION_FIELDS,
        }
    }
}

fn read_type(checker: &mut Checker, entry: &Node<'_>) -> Option<SettingType> {
    let Tree::Object(fields) = entry.value else {
        checker.report(entry, ProblemKind::wrong("an object"));
        return None;
    };

    let Some((name, value)) = fields.iter().find(|(name, _)| name == "type") else {
        checker.report(&entry.child("type", entry.value), ProblemKind::Missing);
        return None;
    };

    let written = entry.child(name, value);
    let setting_type = written.text().and_then(SettingType::parse);

    if setting_type.is_none() {
        checker.report(&written, ProblemKind::wrong(SETTING_TYPES));
    }

    setting_type
}

fn read_kind(checker: &mut Checker, setting: &Object<'_>, setting_type: SettingType) -> Option<SettingKind> {
    match setting_type {
        SettingType::Text => Some(SettingKind::Text),
        SettingType::Secret => Some(SettingKind::Secret),
        SettingType::Url => Some(SettingKind::Url),
        SettingType::Toggle => Some(SettingKind::Toggle),
        SettingType::Select => {
            let options = checker.required(setting, "options")?;

            Some(SettingKind::Select(checker.list_by_id(&options, read_choice)))
        }
        SettingType::Action => checker.has_required_function(setting, "run").then_some(SettingKind::Action),
    }
}

pub(super) fn read_setting(checker: &mut Checker, entry: &Node<'_>) -> Option<Setting> {
    // The type is read first: which other fields are known depends on it.
    let setting_type = read_type(checker, entry)?;
    let setting = checker.object(entry, setting_type.fields())?;
    let title = checker.title(&setting);
    let kind = read_kind(checker, &setting, setting_type)?;

    Some(Setting { key: setting.name(), title: title?, kind })
}
