//! Values of the manifest together with the names that lead to them.

use crate::manifest::tree::Tree;

#[derive(Debug, Clone)]
pub(super) struct Node<'tree> {
    /// From the outermost object to this value; elements of a list go by number.
    pub(super) path: Vec<String>,

    pub(super) value: &'tree Tree,
}

/// A node known to be an object, with its unknown fields already reported.
#[derive(Debug)]
pub(super) struct Object<'tree> {
    pub(super) node: Node<'tree>,
    pub(super) fields: &'tree [(String, Tree)],
}

impl<'tree> Node<'tree> {
    pub(super) const fn root(value: &'tree Tree) -> Self {
        Self { path: Vec::new(), value }
    }

    pub(super) fn child(&self, name: &str, value: &'tree Tree) -> Self {
        let path = self.path.iter().cloned().chain([name.to_owned()]).collect();

        Self { path, value }
    }

    pub(super) fn text(&self) -> Option<&'tree str> {
        if let Tree::Text(text) = self.value { Some(text) } else { None }
    }
}

impl<'tree> Object<'tree> {
    pub(super) fn get(&self, name: &str) -> Option<Node<'tree>> {
        let (_, value) = self.fields.iter().find(|(key, _)| key == name)?;

        Some(self.node.child(name, value))
    }

    /// The key this object is stored under.
    pub(super) fn name(&self) -> String {
        self.node.path.last().cloned().unwrap_or_default()
    }
}
