use super::button::Button;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub enum Identifier {
    Id(usize),
    Name(String),
}

/// Wrapper around a hashmap of workspace buttons,
/// which can be found using the workspace ID,
/// or their name for favourites.
#[derive(Debug)]
pub struct ButtonMap {
    map: HashMap<Identifier, Button>,
}

impl ButtonMap {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    /// Gets the identifiers of all buttons currently showing workspace `id`.
    pub fn identifiers_for(&self, id: usize) -> Vec<Identifier> {
        self.map
            .iter()
            .filter(|(_, button)| button.workspace_id() == Some(id))
            .map(|(identifier, _)| identifier.clone())
            .collect()
    }
}

impl Deref for ButtonMap {
    type Target = HashMap<Identifier, Button>;

    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl DerefMut for ButtonMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.map
    }
}
