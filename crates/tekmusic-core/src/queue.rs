//! The play queue: order, shuffle (a fixed shuffled order, so Previous works), repeat
//! (off / all / one), and save/restore with the resume position.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    /// Unique per queue entry (the same track can be queued twice).
    pub entry: u64,
    pub track_id: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Queue {
    items: Vec<QueueItem>,
    /// Play order: indexes into `items`. Identity when shuffle is off.
    order: Vec<usize>,
    /// Position in `order`.
    cursor: Option<usize>,
    shuffle: bool,
    repeat: Repeat,
    next_entry: u64,
    seed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedQueue {
    pub items: Vec<QueueItem>,
    pub order: Vec<usize>,
    pub cursor: Option<usize>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub next_entry: u64,
    pub seed: u64,
    pub position_ms: u64,
}

impl SavedQueue {
    pub fn from_queue(q: &Queue, position_ms: u64) -> Self {
        Self { items: q.items.clone(), order: q.order.clone(), cursor: q.cursor, shuffle: q.shuffle, repeat: q.repeat, next_entry: q.next_entry, seed: q.seed, position_ms }
    }
    pub fn into_queue(self) -> (Queue, u64) {
        let mut q = Queue { items: self.items, order: self.order, cursor: self.cursor, shuffle: self.shuffle, repeat: self.repeat, next_entry: self.next_entry, seed: self.seed };
        // Repair anything inconsistent (hand-edited or from an older version).
        let n = q.items.len();
        let mut seen = vec![false; n];
        let valid = q.order.len() == n && q.order.iter().all(|&i| i < n && !std::mem::replace(&mut seen[i], true));
        if !valid {
            q.order = (0..n).collect();
        }
        if q.cursor.is_some_and(|c| c >= n) {
            q.cursor = if n > 0 { Some(0) } else { None };
        }
        q.next_entry = q.next_entry.max(q.items.iter().map(|i| i.entry + 1).max().unwrap_or(1));
        (q, self.position_ms)
    }
}

/// Small deterministic PRNG (SplitMix64) so a shuffle can be saved and restored exactly.
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Queue {
    pub fn new() -> Self {
        Self { next_entry: 1, seed: 0x7EC_7_21BE, ..Default::default() }
    }
    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn shuffle(&self) -> bool {
        self.shuffle
    }
    pub fn repeat(&self) -> Repeat {
        self.repeat
    }
    pub fn set_repeat(&mut self, r: Repeat) {
        self.repeat = r;
    }

    /// Items in the order they will play.
    pub fn play_order(&self) -> Vec<QueueItem> {
        self.order.iter().map(|&i| self.items[i]).collect()
    }

    pub fn cursor_pos(&self) -> Option<usize> {
        self.cursor
    }

    pub fn current(&self) -> Option<QueueItem> {
        self.cursor.and_then(|c| self.order.get(c)).map(|&i| self.items[i])
    }

    fn new_item(&mut self, track_id: i64) -> QueueItem {
        let it = QueueItem { entry: self.next_entry.max(1), track_id };
        self.next_entry = it.entry + 1;
        it
    }

    /// Replaces the queue with these tracks, starting at `start` (index into `tracks`).
    pub fn set_tracks(&mut self, tracks: &[i64], start: usize) {
        self.items.clear();
        for t in tracks {
            let it = self.new_item(*t);
            self.items.push(it);
        }
        self.order = (0..self.items.len()).collect();
        self.cursor = if self.items.is_empty() { None } else { Some(start.min(self.items.len() - 1)) };
        if self.shuffle {
            self.reshuffle();
        }
    }

    pub fn append(&mut self, tracks: &[i64]) {
        for t in tracks {
            let it = self.new_item(*t);
            self.items.push(it);
            self.order.push(self.items.len() - 1);
        }
        if self.cursor.is_none() && !self.items.is_empty() {
            self.cursor = Some(0);
        }
    }

    /// Queues tracks to play right after the current one.
    pub fn insert_next(&mut self, tracks: &[i64]) {
        let at = self.cursor.map(|c| c + 1).unwrap_or(0);
        for (k, t) in tracks.iter().enumerate() {
            let it = self.new_item(*t);
            self.items.push(it);
            self.order.insert(at + k, self.items.len() - 1);
        }
        if self.cursor.is_none() && !self.items.is_empty() {
            self.cursor = Some(0);
        }
    }

    pub fn remove(&mut self, entry: u64) {
        let Some(idx) = self.items.iter().position(|i| i.entry == entry) else { return };
        let opos = self.order.iter().position(|&i| i == idx).unwrap();
        self.items.remove(idx);
        self.order.remove(opos);
        for o in self.order.iter_mut() {
            if *o > idx {
                *o -= 1;
            }
        }
        self.cursor = match self.cursor {
            _ if self.items.is_empty() => None,
            Some(c) if opos < c => Some(c - 1),
            Some(c) if c >= self.order.len() => Some(self.order.len() - 1),
            c => c,
        };
    }

    /// Moves an entry to a new place in the play order.
    pub fn move_entry(&mut self, entry: u64, to: usize) {
        let Some(idx) = self.items.iter().position(|i| i.entry == entry) else { return };
        let from = self.order.iter().position(|&i| i == idx).unwrap();
        let cur_idx = self.cursor.map(|c| self.order[c]);
        let v = self.order.remove(from);
        let to = to.min(self.order.len());
        self.order.insert(to, v);
        if let Some(ci) = cur_idx {
            self.cursor = self.order.iter().position(|&i| i == ci);
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.cursor = None;
    }

    pub fn jump_to(&mut self, entry: u64) -> Option<QueueItem> {
        let idx = self.items.iter().position(|i| i.entry == entry)?;
        self.cursor = self.order.iter().position(|&i| i == idx);
        self.current()
    }

    fn reshuffle(&mut self) {
        // Current track first, the rest Fisher-Yates shuffled.
        let cur = self.cursor.map(|c| self.order[c]);
        let mut rest: Vec<usize> = (0..self.items.len()).filter(|i| Some(*i) != cur).collect();
        let mut s = self.seed;
        for i in (1..rest.len()).rev() {
            let j = (splitmix(&mut s) % (i as u64 + 1)) as usize;
            rest.swap(i, j);
        }
        self.seed = s;
        self.order = cur.into_iter().chain(rest).collect();
        if cur.is_some() {
            self.cursor = Some(0);
        }
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.reshuffle();
        } else {
            let cur = self.cursor.map(|c| self.order[c]);
            self.order = (0..self.items.len()).collect();
            self.cursor = cur;
        }
    }

    pub fn set_seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    /// What plays after the current track ends on its own (gapless preload uses this).
    pub fn peek_auto_next(&self) -> Option<QueueItem> {
        let c = self.cursor?;
        match self.repeat {
            Repeat::One => self.current(),
            Repeat::All if c + 1 >= self.order.len() => self.order.first().map(|&i| self.items[i]),
            _ => self.order.get(c + 1).map(|&i| self.items[i]),
        }
    }

    /// The current track ended by itself.
    pub fn advance_auto(&mut self) -> Option<QueueItem> {
        let next = self.peek_auto_next()?;
        if self.repeat != Repeat::One {
            let c = self.cursor.unwrap();
            self.cursor = Some(if c + 1 >= self.order.len() { 0 } else { c + 1 });
        }
        Some(next)
    }

    /// The Next button (repeat-one still moves on).
    pub fn next(&mut self) -> Option<QueueItem> {
        let c = self.cursor?;
        if c + 1 < self.order.len() {
            self.cursor = Some(c + 1);
        } else if self.repeat != Repeat::Off {
            self.cursor = Some(0);
        } else {
            return None;
        }
        self.current()
    }

    /// The Previous button.
    pub fn prev(&mut self) -> Option<QueueItem> {
        let c = self.cursor?;
        if c > 0 {
            self.cursor = Some(c - 1);
        } else if self.repeat == Repeat::All && !self.order.is_empty() {
            self.cursor = Some(self.order.len() - 1);
        }
        self.current()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(q: &Queue) -> Vec<i64> {
        q.play_order().iter().map(|i| i.track_id).collect()
    }

    #[test]
    fn order_next_prev_and_repeat() {
        let mut q = Queue::new();
        q.set_tracks(&[10, 20, 30], 0);
        assert_eq!(q.current().unwrap().track_id, 10);
        assert_eq!(q.peek_auto_next().unwrap().track_id, 20);
        assert_eq!(q.next().unwrap().track_id, 20);
        assert_eq!(q.next().unwrap().track_id, 30);
        assert!(q.next().is_none(), "end of queue with repeat off");
        assert!(q.peek_auto_next().is_none());
        q.set_repeat(Repeat::All);
        assert_eq!(q.peek_auto_next().unwrap().track_id, 10);
        assert_eq!(q.advance_auto().unwrap().track_id, 10);
        q.set_repeat(Repeat::One);
        assert_eq!(q.advance_auto().unwrap().track_id, 10, "repeat one replays");
        assert_eq!(q.next().unwrap().track_id, 20, "Next still moves on in repeat one");
        assert_eq!(q.prev().unwrap().track_id, 10);
    }

    #[test]
    fn shuffle_keeps_current_first_and_every_track_once() {
        let mut q = Queue::new();
        let tracks: Vec<i64> = (1..=50).collect();
        q.set_tracks(&tracks, 7);
        q.set_shuffle(true);
        assert_eq!(q.current().unwrap().track_id, 8);
        let mut o = ids(&q);
        assert_eq!(o[0], 8);
        assert_ne!(o, tracks, "order changed");
        o.sort();
        assert_eq!(o, tracks, "nothing lost or doubled");
        q.next();
        let second = q.current().unwrap().track_id;
        q.set_shuffle(false);
        assert_eq!(q.current().unwrap().track_id, second, "turning shuffle off keeps the current track");
        assert_eq!(ids(&q), tracks);
    }

    #[test]
    fn insert_next_remove_move_and_save_restore() {
        let mut q = Queue::new();
        q.set_tracks(&[1, 2, 3], 1);
        q.insert_next(&[9]);
        assert_eq!(ids(&q), vec![1, 2, 9, 3]);
        let e9 = q.play_order()[2].entry;
        q.move_entry(e9, 0);
        assert_eq!(ids(&q), vec![9, 1, 2, 3]);
        assert_eq!(q.current().unwrap().track_id, 2, "moving others keeps the current track");
        let e1 = q.play_order()[1].entry;
        q.remove(e1);
        assert_eq!(ids(&q), vec![9, 2, 3]);
        assert_eq!(q.current().unwrap().track_id, 2);
        q.set_shuffle(true);
        let saved = SavedQueue::from_queue(&q, 61_500);
        let json = serde_json::to_string(&saved).unwrap();
        let (r, pos) = serde_json::from_str::<SavedQueue>(&json).unwrap().into_queue();
        assert_eq!(pos, 61_500);
        assert_eq!(r, q, "restored exactly, shuffle order included");
        q.append(&[2]);
        let entries: std::collections::HashSet<u64> = q.items().iter().map(|i| i.entry).collect();
        assert_eq!(entries.len(), q.len(), "same track twice gets two entries");
    }
}
