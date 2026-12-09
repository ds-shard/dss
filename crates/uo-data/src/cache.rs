//! Bounded least-recently-used cache for decoded client data blocks.

use std::collections::HashMap;
use std::hash::Hash;

/// Snapshot of a block cache: occupancy plus hit, miss and eviction counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    /// Lookups satisfied from the cache.
    pub hits: u64,
    /// Lookups that had to read and decode a block.
    pub misses: u64,
    /// Entries removed to make room for newer ones.
    pub evictions: u64,
    /// Entries currently held.
    pub entries: usize,
    /// Maximum number of entries.
    pub capacity: usize,
}

/// One cached value plus its links in the recency list.
#[derive(Debug)]
struct Entry<K, V> {
    value: V,
    newer: Option<K>,
    older: Option<K>,
}

/// Fixed-capacity cache that evicts the least recently used key.
///
/// Keys are stored in the links themselves (no indices), so every access goes through
/// [`HashMap::get`] and no internal state is ever indexed unchecked.
#[derive(Debug)]
pub(crate) struct LruCache<K, V> {
    capacity: usize,
    map: HashMap<K, Entry<K, V>>,
    newest: Option<K>,
    oldest: Option<K>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl<K: Copy + Eq + Hash, V> LruCache<K, V> {
    /// Creates a cache holding at most `capacity` entries (zero disables caching).
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            map: HashMap::new(),
            newest: None,
            oldest: None,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Occupancy and counters.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    pub(crate) fn stats(&self) -> CacheStats {
        CacheStats {
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
            entries: self.map.len(),
            capacity: self.capacity,
        }
    }

    /// Removes `key` from the recency list (the map entry is left in place).
    fn detach(&mut self, key: &K) {
        let Some(entry) = self.map.get(key) else {
            return;
        };
        let newer = entry.newer;
        let older = entry.older;
        match newer {
            Some(newer) => {
                if let Some(entry) = self.map.get_mut(&newer) {
                    entry.older = older;
                }
            }
            None => self.newest = older,
        }
        match older {
            Some(older) => {
                if let Some(entry) = self.map.get_mut(&older) {
                    entry.newer = newer;
                }
            }
            None => self.oldest = newer,
        }
        if let Some(entry) = self.map.get_mut(key) {
            entry.newer = None;
            entry.older = None;
        }
    }

    /// Makes `key` the most recently used entry.
    fn attach_newest(&mut self, key: &K) {
        match self.newest {
            Some(newest) => {
                if let Some(entry) = self.map.get_mut(&newest) {
                    entry.newer = Some(*key);
                }
            }
            None => self.oldest = Some(*key),
        }
        let previous_newest = self.newest;
        if let Some(entry) = self.map.get_mut(key) {
            entry.newer = None;
            entry.older = previous_newest;
        }
        self.newest = Some(*key);
    }

    /// Returns the value for `key`, marking it as most recently used.
    pub(crate) fn get(&mut self, key: &K) -> Option<&V> {
        if !self.map.contains_key(key) {
            self.misses += 1;
            return None;
        }
        self.hits += 1;
        self.detach(key);
        self.attach_newest(key);
        self.map.get(key).map(|entry| &entry.value)
    }

    /// Inserts or replaces `value`, evicting the least recently used entries when full.
    pub(crate) fn insert(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            return;
        }
        if let Some(entry) = self.map.get_mut(&key) {
            entry.value = value;
            self.detach(&key);
            self.attach_newest(&key);
            return;
        }
        while self.map.len() >= self.capacity {
            let Some(oldest) = self.oldest else {
                break;
            };
            self.detach(&oldest);
            self.map.remove(&oldest);
            self.evictions += 1;
        }
        self.map.insert(
            key,
            Entry {
                value,
                newer: None,
                older: self.newest,
            },
        );
        self.attach_newest(&key);
    }

    /// Keys ordered from most to least recently used (test helper).
    #[cfg(test)]
    pub(crate) fn recency(&self) -> Vec<K> {
        let mut order = Vec::with_capacity(self.map.len());
        let mut cursor = self.newest;
        while let Some(key) = cursor {
            order.push(key);
            cursor = self.map.get(&key).and_then(|entry| entry.older);
        }
        order
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_and_promotes_on_hit() {
        let mut cache = LruCache::with_capacity(2);
        cache.insert(1, 10);
        cache.insert(2, 20);
        assert_eq!(cache.get(&1), Some(&10));
        // 3 evicts 2 (the least recently used), not 1.
        cache.insert(3, 30);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.recency(), vec![3, 1]);
        assert_eq!(cache.get(&2), None);
        assert_eq!(cache.get(&1), Some(&10));
        assert_eq!(cache.get(&3), Some(&30));
    }

    #[test]
    fn replacing_a_key_refreshes_its_recency_without_evicting() {
        let mut cache = LruCache::with_capacity(2);
        cache.insert(1, 10);
        cache.insert(2, 20);
        cache.insert(1, 11);
        assert_eq!(cache.recency(), vec![1, 2]);
        assert_eq!(cache.get(&1), Some(&11));
        assert_eq!(
            cache.stats(),
            CacheStats {
                hits: 1,
                misses: 0,
                evictions: 0,
                entries: 2,
                capacity: 2,
            }
        );
    }

    #[test]
    fn zero_capacity_disables_caching() {
        let mut cache = LruCache::with_capacity(0);
        cache.insert(1, 10);
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get(&1), None);
        assert_eq!(cache.stats().misses, 1);
    }

    #[test]
    fn every_insert_order_ends_up_evicting_the_oldest_entries() {
        let mut cache = LruCache::with_capacity(3);
        for key in 0..10 {
            cache.insert(key, key * 2);
        }
        assert_eq!(cache.recency(), vec![9, 8, 7]);
        assert_eq!(cache.stats().evictions, 7);
        for key in 0..7 {
            assert_eq!(cache.get(&key), None);
        }
        for key in 7..10 {
            assert_eq!(cache.get(&key), Some(&(key * 2)));
        }
        assert_eq!(cache.stats().misses, 7);
        assert_eq!(cache.stats().hits, 3);
    }
}
