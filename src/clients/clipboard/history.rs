use super::{Event, State};
use crate::channels::SyncSenderExt;
use crate::clients::wayland::{ClipboardItem, ClipboardValue};
use std::collections::VecDeque;
use tokio::sync::broadcast;

/// The history size used until a consumer requests one.
const DEFAULT_CAPACITY: usize = 10;

/// A bounded list of copied items,
/// which broadcasts an event for each change.
#[derive(Debug)]
pub struct History {
    /// All tracked clipboard items,
    /// sorted with the oldest first.
    items: VecDeque<ClipboardItem>,
    /// The ID of the currently active item.
    active: Option<usize>,
    capacity: Option<usize>,
    tx: broadcast::Sender<Event>,
}

impl History {
    pub fn new(tx: broadcast::Sender<Event>) -> Self {
        Self {
            items: VecDeque::new(),
            active: None,
            capacity: None,
            tx,
        }
    }

    pub fn get(&self, id: usize) -> Option<ClipboardItem> {
        self.items.iter().find(|item| item.id == id).cloned()
    }

    pub fn state(&self) -> State {
        State {
            items: self.items.iter().cloned().collect(),
            active: self.active.and_then(|id| self.get(id)),
        }
    }

    /// Grows the history to hold at least `capacity` items.
    pub fn request_capacity(&mut self, capacity: usize) {
        self.capacity = self.capacity.max(Some(capacity));
        self.evict();
    }

    /// Adds a new item to the history.
    ///
    /// If an item with the same content already exists,
    /// it is activated instead of adding a duplicate.
    pub fn push(&mut self, item: ClipboardItem) {
        if matches!(*item.value, ClipboardValue::Other) {
            self.active = None;
            self.tx.send_expect(Event::Deactivate);
            return;
        }

        let existing = self
            .items
            .iter()
            .find(|it| it.mime_type == item.mime_type && it.value == item.value);

        if let Some(existing) = existing {
            self.activate(existing.id);
            return;
        }

        let id = item.id;
        self.items.push_back(item.clone());
        self.tx.send_expect(Event::Add(item));

        self.activate(id);
        self.evict();
    }

    /// Marks an item as the active one.
    pub fn activate(&mut self, id: usize) {
        if let Some(item) = self.get(id) {
            self.active = Some(id);
            self.tx.send_expect(Event::Activate(item));
        }
    }

    pub fn remove(&mut self, id: usize) {
        if let Some(index) = self.items.iter().position(|item| item.id == id) {
            self.items.remove(index);
            self.removed(id);
        }
    }

    pub fn clear(&mut self) {
        while let Some(item) = self.items.pop_front() {
            self.removed(item.id);
        }
    }

    /// Removes the oldest items until the history is within capacity.
    fn evict(&mut self) {
        let capacity = self.capacity.unwrap_or(DEFAULT_CAPACITY);

        while self.items.len() > capacity
            && let Some(item) = self.items.pop_front()
        {
            self.removed(item.id);
        }
    }

    fn removed(&mut self, id: usize) {
        self.active.take_if(|active| *active == id);
        self.tx.send_expect(Event::Remove(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn history() -> (History, broadcast::Receiver<Event>) {
        let (tx, rx) = broadcast::channel(16);
        (History::new(tx), rx)
    }

    /// Takes all events sent since the last call.
    fn events(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn item(id: usize, value: ClipboardValue) -> ClipboardItem {
        ClipboardItem {
            id,
            value: Arc::new(value),
            mime_type: "text/plain".into(),
        }
    }

    fn text(id: usize, value: &str) -> ClipboardItem {
        item(id, ClipboardValue::Text(value.to_string()))
    }

    fn ids(history: &History) -> Vec<usize> {
        history.items.iter().map(|item| item.id).collect()
    }

    #[test]
    fn push_duplicate_activates_existing() {
        let (mut history, mut rx) = history();
        history.push(text(1, "a"));
        history.push(text(2, "b"));
        events(&mut rx);

        history.push(text(3, "a"));

        assert!(matches!(&events(&mut rx)[..], [Event::Activate(item)] if item.id == 1));
        assert_eq!(ids(&history), [1, 2]);
        assert_eq!(history.active, Some(1));
    }

    #[test]
    fn push_unsupported_deactivates_without_storing() {
        let (mut history, mut rx) = history();
        history.push(text(1, "a"));
        events(&mut rx);

        history.push(item(usize::MAX, ClipboardValue::Other));

        assert!(matches!(&events(&mut rx)[..], [Event::Deactivate]));
        assert_eq!(ids(&history), [1]);
        assert!(history.state().active.is_none());
    }

    #[test]
    fn push_adds_and_evicts_oldest() {
        let (mut history, mut rx) = history();
        history.request_capacity(2);
        history.push(text(1, "a"));
        history.push(text(2, "b"));
        events(&mut rx);

        history.push(text(3, "c"));

        assert!(matches!(
            &events(&mut rx)[..],
            [Event::Add(added), Event::Activate(activated), Event::Remove(1)]
                if added.id == 3 && activated.id == 3
        ));
        assert_eq!(ids(&history), [2, 3]);
        assert_eq!(history.active, Some(3));
    }

    #[test]
    fn capacity_is_largest_requested() {
        let (mut history, mut rx) = history();
        for id in 0..5 {
            history.push(text(id, &id.to_string()));
        }
        events(&mut rx);

        // first request replaces the default
        history.request_capacity(3);
        assert!(matches!(
            &events(&mut rx)[..],
            [Event::Remove(0), Event::Remove(1)]
        ));

        history.request_capacity(1);
        assert!(events(&mut rx).is_empty());
        assert_eq!(ids(&history), [2, 3, 4]);

        history.request_capacity(4);
        history.push(text(5, "5"));
        assert_eq!(ids(&history), [2, 3, 4, 5]);
    }

    #[test]
    fn remove_clears_active() {
        let (mut history, mut rx) = history();
        history.push(text(1, "a"));
        events(&mut rx);

        history.remove(1);
        assert!(matches!(&events(&mut rx)[..], [Event::Remove(1)]));
        assert_eq!(history.active, None);

        history.remove(1);
        assert!(events(&mut rx).is_empty());
    }
}
