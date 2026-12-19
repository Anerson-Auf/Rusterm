use super::Listing;
use std::collections::VecDeque;

const FOLDERS: usize = 8;
const BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Cache {
    folders: VecDeque<(Listing, usize)>,
    bytes: usize,
}

impl Cache {
    pub fn take(&mut self, path: &str) -> Option<Listing> {
        let i = self
            .folders
            .iter()
            .position(|(list, _)| list.path == path)?;
        let (list, size) = self.folders.remove(i)?;
        self.bytes -= size;
        Some(list)
    }

    pub fn remember(&mut self, list: Listing) {
        self.take(&list.path);
        let size = list.path.capacity()
            + list.entries.capacity() * size_of::<super::Entry>()
            + list
                .entries
                .iter()
                .map(|e| e.name.capacity())
                .sum::<usize>();
        if size > BYTES {
            return;
        }
        while self.folders.len() >= FOLDERS || self.bytes + size > BYTES {
            let Some((_, old)) = self.folders.pop_front() else {
                break;
            };
            self.bytes -= old;
        }
        self.bytes += size;
        self.folders.push_back((list, size));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::files::Entry;

    fn listing(id: usize, capacity: usize) -> Listing {
        Listing {
            path: format!("/{id}"),
            entries: vec![Entry {
                hidden: false,
                stamp: None,
                name: String::with_capacity(capacity),
                size: 0,
                directory: false,
            }],
            skipped: 0,
        }
    }

    #[test]
    fn bounded_by_entry_storage_and_folder_count() {
        let mut cache = Cache::default();
        for id in 0..=FOLDERS {
            cache.remember(listing(id, 32));
        }
        assert!(cache.take("/0").is_none());
        let before = cache.bytes;
        cache.remember(listing(1, 32));
        assert_eq!(before, cache.bytes);
        let mut large = listing(15, BYTES / 2);
        let address = large.entries.as_ptr();
        cache.remember(large);
        cache.remember(listing(16, BYTES));
        assert!(cache.take("/16").is_none());
        large = cache.take("/15").unwrap();
        assert_eq!(large.entries.as_ptr(), address);
        cache.remember(large);
        cache.remember(listing(18, BYTES / 2));
        assert!(cache.take("/15").is_none());
        assert!(cache.take("/18").is_some());
        assert_eq!(cache.bytes, 0);
    }
}
