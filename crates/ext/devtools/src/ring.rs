//! A bounded list read with a cursor: what the frames of a watched session and the turn records
//! are kept in.
//!
//! Each item is numbered from 1 as it comes (`n`); the oldest go once there are more than the ring
//! keeps. A reader passes the last `n` it has (`after`) and gets what came since, oldest first, and
//! how many it can no longer get (`skipped`); with no cursor it gets the newest. An answer is held
//! under a size as well as a count, so one that has to fit in a frame does.

use std::collections::VecDeque;

use serde_json::Value;

/// One item kept, with its number and its size as written.
#[derive(Debug, Clone)]
struct Kept {
    n: u64,
    bytes: usize,
    value: Value,
}

/// What a read gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub items: Vec<Value>,
    /// The `n` of the last item given, or the cursor given when there was none.
    pub next: u64,
    /// Items after the cursor the ring no longer has.
    pub skipped: u64,
    /// Items after the last one given that the count or the size left out.
    pub more: bool,
}

#[derive(Debug)]
pub struct Ring {
    items: VecDeque<Kept>,
    capacity: usize,
    /// Written bytes of all items kept, and the most it keeps (the newest always stays).
    total: usize,
    byte_cap: usize,
    last: u64,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        Self { items: VecDeque::new(), capacity: capacity.max(1), total: 0, byte_cap: usize::MAX, last: 0 }
    }

    /// Keep at most about `cap` bytes as well: the oldest go first, however few items that leaves.
    pub fn with_byte_cap(mut self, cap: usize) -> Self {
        self.byte_cap = cap;
        self
    }

    /// Bytes of the items kept.
    pub fn bytes(&self) -> usize {
        self.total
    }

    /// Keep `value` as the next item, with `n` set on it when it is an object; answers its `n`.
    pub fn push(&mut self, mut value: Value) -> u64 {
        self.last += 1;
        let n = self.last;
        if let Some(obj) = value.as_object_mut() {
            obj.insert("n".into(), Value::from(n));
        }
        let bytes = serde_json::to_vec(&value).map(|v| v.len()).unwrap_or(0);
        self.items.push_back(Kept { n, bytes, value });
        self.total += bytes;
        while self.items.len() > self.capacity || (self.total > self.byte_cap && self.items.len() > 1) {
            if let Some(gone) = self.items.pop_front() {
                self.total -= gone.bytes;
            }
        }
        n
    }

    /// The `n` of the newest item; 0 before the first.
    pub fn last(&self) -> u64 {
        self.last
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// What came after `after`, oldest first; with none, the newest. At most `limit` items and
    /// about `budget` bytes (always one, however large), only those `keep` keeps.
    pub fn read(&self, after: Option<u64>, limit: usize, budget: usize, keep: impl Fn(&Value) -> bool) -> Read {
        let limit = limit.max(1);
        let oldest = self.items.front().map_or(self.last + 1, |k| k.n);
        let mut picked: Vec<&Kept> = Vec::new();
        let mut size = 0usize;
        let mut more = false;
        match after {
            Some(after) => {
                for kept in self.items.iter().filter(|k| k.n > after && keep(&k.value)) {
                    if picked.len() == limit || (!picked.is_empty() && size + kept.bytes > budget) {
                        more = true;
                        break;
                    }
                    size += kept.bytes;
                    picked.push(kept);
                }
            }
            None => {
                for kept in self.items.iter().rev().filter(|k| keep(&k.value)) {
                    if picked.len() == limit || (!picked.is_empty() && size + kept.bytes > budget) {
                        break;
                    }
                    size += kept.bytes;
                    picked.push(kept);
                }
                picked.reverse();
            }
        }
        let skipped = after.map_or(0, |after| oldest.saturating_sub(after + 1));
        // Nothing given: the reader is up to date as far as it filters, so it moves on to the
        // newest, past what it does not want.
        let next = picked.last().map_or(self.last.max(after.unwrap_or(0)), |k| k.n);
        Read { items: picked.into_iter().map(|k| k.value.clone()).collect(), next, skipped, more }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ns(read: &Read) -> Vec<u64> {
        read.items.iter().map(|v| v["n"].as_u64().unwrap()).collect()
    }

    #[test]
    fn a_reader_gets_what_came_since_its_cursor_and_hears_what_it_lost() {
        let mut ring = Ring::new(3);
        for i in 0..5 {
            ring.push(json!({"i": i}));
        }
        assert_eq!((ring.len(), ring.last()), (3, 5));
        let all = |_: &Value| true;
        let newest = ring.read(None, 2, usize::MAX, all);
        assert_eq!((ns(&newest), newest.next, newest.skipped, newest.more), (vec![4, 5], 5, 0, false));
        let since = ring.read(Some(1), 10, usize::MAX, all);
        assert_eq!((ns(&since), since.next, since.skipped), (vec![3, 4, 5], 5, 1), "2 is gone");
        let cut = ring.read(Some(2), 1, usize::MAX, all);
        assert_eq!((ns(&cut), cut.next, cut.more), (vec![3], 3, true));
        let none = ring.read(Some(5), 10, usize::MAX, all);
        assert_eq!((none.items.len(), none.next, none.skipped), (0, 5, 0));
    }

    #[test]
    fn a_byte_cap_drops_the_oldest_even_when_the_count_allows_more() {
        let mut ring = Ring::new(100).with_byte_cap(1000);
        for _ in 0..10 {
            ring.push(json!({"pad": "x".repeat(300)}));
        }
        assert!(ring.bytes() <= 1000 && ring.len() < 10, "{} bytes in {}", ring.bytes(), ring.len());
        assert_eq!(ring.last(), 10);
        let newest = ring.read(None, 1, usize::MAX, |_| true);
        assert_eq!(newest.next, 10, "the newest stays");
        // One item larger than the cap is still kept.
        let mut big = Ring::new(100).with_byte_cap(10);
        big.push(json!({"pad": "x".repeat(300)}));
        assert_eq!(big.len(), 1);
    }

    #[test]
    fn a_filter_and_a_size_bound_what_is_given() {
        let mut ring = Ring::new(10);
        for i in 0..6 {
            ring.push(json!({"turn": if i % 2 == 0 { "a" } else { "b" }, "pad": "x".repeat(100)}));
        }
        let only_a = |v: &Value| v["turn"] == "a";
        let read = ring.read(Some(0), 10, usize::MAX, only_a);
        assert_eq!(ns(&read), vec![1, 3, 5]);
        // A filter that gives nothing moves the cursor to the newest, past what it leaves out.
        let read = ring.read(Some(5), 10, usize::MAX, only_a);
        assert_eq!((read.items.len(), read.next), (0, 6));
        // One item always comes, however large; then the budget stops it.
        let read = ring.read(Some(0), 10, 150, |_| true);
        assert_eq!((ns(&read), read.more), (vec![1], true));
    }
}
