//! What `definePlugin` was given, as data: functions stay as marks, and fields keep the author's order.

use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};

const FUNCTION_MARK: &str = "\0function";

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tree {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Self>),
    Object(Vec<(String, Self)>),
    Function,
}

struct TreeVisitor;

impl<'de> Deserialize<'de> for Tree {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(TreeVisitor)
    }
}

impl<'de> Visitor<'de> for TreeVisitor {
    type Value = Tree;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_unit<E>(self) -> Result<Tree, E> {
        Ok(Tree::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Tree, E> {
        Ok(Tree::Bool(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Tree, E> {
        Ok(Tree::Number(value))
    }

    #[expect(clippy::cast_precision_loss, reason = "the number comes from JavaScript, where it is a double")]
    fn visit_i64<E>(self, value: i64) -> Result<Tree, E> {
        Ok(Tree::Number(value as f64))
    }

    #[expect(clippy::cast_precision_loss, reason = "the number comes from JavaScript, where it is a double")]
    fn visit_u64<E>(self, value: u64) -> Result<Tree, E> {
        Ok(Tree::Number(value as f64))
    }

    fn visit_str<E>(self, value: &str) -> Result<Tree, E> {
        // The mark is written by `describe` of the JS prelude. No text an author writes begins with a zero character.
        Ok(if value == FUNCTION_MARK { Tree::Function } else { Tree::Text(value.to_owned()) })
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Tree, A::Error> {
        let mut list = Vec::new();

        while let Some(item) = items.next_element()? {
            list.push(item);
        }

        Ok(Tree::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Tree, A::Error> {
        let mut object = Vec::new();

        while let Some(field) = fields.next_entry()? {
            object.push(field);
        }

        Ok(Tree::Object(object))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_keep_their_order_and_functions_are_marked() -> Result<(), serde_json::Error> {
        let tree: Tree = serde_json::from_str(r#"{"z":1,"a":["\u0000function",null]}"#)?;

        let list = Tree::List(vec![Tree::Function, Tree::Null]);
        assert_eq!(tree, Tree::Object(vec![("z".to_owned(), Tree::Number(1.0)), ("a".to_owned(), list)]));

        Ok(())
    }
}
