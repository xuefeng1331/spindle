//! The play queue: what plays next, with repeat and shuffle. Items are library track indices.
use crate::config::Repeat;

pub struct Queue {
    /// Album (or playlist) order.
    items: Vec<usize>,
    /// Playing order: `items`, or a shuffle of it.
    order: Vec<usize>,
    pos: usize,
    repeat: Repeat,
    rng: u64,
    /// Songs that failed to load: kept in place (so positions don't shift) and skipped.
    dead: Vec<usize>,
}

impl Queue {
    /// `start` is the position in `items` of the song to play first.
    pub fn new(items: Vec<usize>, start: usize, shuffle: bool, repeat: Repeat, seed: u64) -> Queue {
        let pos = start.min(items.len().saturating_sub(1));
        let mut q = Queue { order: items.clone(), items, pos, repeat, rng: seed.max(1), dead: Vec::new() };
        if shuffle {
            q.set_shuffle(true);
        }
        q
    }

    pub fn current(&self) -> Option<usize> {
        self.order.get(self.pos).copied()
    }

    fn alive(&self, i: usize) -> bool {
        !self.dead.contains(&self.order[i])
    }

    /// The next playable position after the current one; with `wrap` it goes round (back to the current song if
    /// it's the only playable one).
    fn next_pos(&self, wrap: bool) -> Option<usize> {
        let n = self.order.len();
        (1..=n).map(|k| self.pos + k).take_while(|&i| wrap || i < n).map(|i| i % n).find(|&i| self.alive(i))
    }

    /// Where the end of the current song leads.
    fn after_end(&self) -> Option<usize> {
        match self.repeat {
            Repeat::One if self.current().is_some_and(|c| !self.dead.contains(&c)) => Some(self.pos),
            Repeat::Off => self.next_pos(false),
            _ => self.next_pos(true),
        }
    }

    /// The current song ended by itself.
    pub fn advance(&mut self) -> Option<usize> {
        self.pos = self.after_end()?;
        self.current()
    }

    /// What `advance` would return, for gapless preloading.
    pub fn peek_next(&self) -> Option<usize> {
        self.after_end().map(|p| self.order[p])
    }

    /// The ⏭ button: always moves on, wrapping round whatever the repeat mode.
    pub fn skip_next(&mut self) -> Option<usize> {
        self.pos = self.next_pos(true)?;
        self.current()
    }

    /// Back to the first playable song (Play after the queue ended).
    pub fn restart(&mut self) -> Option<usize> {
        self.pos = (0..self.order.len()).find(|&i| self.alive(i))?;
        self.current()
    }

    /// The ⏮ button: the previous playable song; at the start it stays put.
    pub fn prev(&mut self) -> Option<usize> {
        if let Some(p) = (0..self.pos).rev().find(|&i| self.alive(i)) {
            self.pos = p;
        }
        self.current()
    }

    /// On: a fresh shuffle with the playing song first. Off: back to album order, still on the playing song.
    pub fn set_shuffle(&mut self, on: bool) {
        let cur = self.current();
        self.order = self.items.clone();
        if on {
            for i in (1..self.order.len()).rev() {
                let j = (self.rand() % (i as u64 + 1)) as usize;
                self.order.swap(i, j);
            }
        }
        let at = cur.and_then(|c| self.order.iter().position(|&x| x == c)).unwrap_or(0);
        if on && !self.order.is_empty() {
            self.order.swap(0, at);
            self.pos = 0;
        } else {
            self.pos = at;
        }
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    pub fn remove_unplayable(&mut self, item: usize) {
        if !self.dead.contains(&item) {
            self.dead.push(item);
        }
    }

    /// xorshift64.
    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: usize, start: usize, shuffle: bool, repeat: Repeat) -> Queue {
        Queue::new((10..10 + n).collect(), start, shuffle, repeat, 42)
    }

    fn drain(q: &mut Queue) -> Vec<usize> {
        std::iter::from_fn(|| q.advance()).take(20).collect()
    }

    #[test]
    fn restart_goes_to_the_first_playable_song() {
        let mut q = q(3, 0, false, Repeat::Off);
        drain(&mut q);
        q.remove_unplayable(10);
        assert_eq!(q.restart(), Some(11));
        assert_eq!(q.peek_next(), Some(12));
        q.remove_unplayable(11);
        q.remove_unplayable(12);
        assert_eq!(q.restart(), None, "nothing left to play");
    }

    #[test]
    fn off_stops_at_end() {
        let mut q = q(3, 0, false, Repeat::Off);
        assert_eq!(q.current(), Some(10));
        assert_eq!(q.peek_next(), Some(11));
        assert_eq!(drain(&mut q), [11, 12]);
        assert_eq!(q.current(), Some(12));
        assert_eq!(q.peek_next(), None);
    }

    #[test]
    fn all_wraps() {
        let mut q = q(3, 1, false, Repeat::All);
        assert_eq!(drain(&mut q)[..5], [12, 10, 11, 12, 10]);
    }

    #[test]
    fn one_repeats_on_advance_but_skip_moves() {
        let mut q = q(3, 2, false, Repeat::One);
        assert_eq!((q.advance(), q.advance()), (Some(12), Some(12)));
        assert_eq!(q.skip_next(), Some(10), "skip moves on, wrapping");
        assert_eq!(q.advance(), Some(10));
    }

    #[test]
    fn skip_wraps_even_when_off() {
        let mut q = q(2, 1, false, Repeat::Off);
        assert_eq!(q.skip_next(), Some(10));
    }

    #[test]
    fn shuffle_keeps_current_first_and_is_permutation() {
        let mut q = q(20, 7, true, Repeat::Off);
        assert_eq!(q.current(), Some(17));
        let mut seen = vec![17];
        seen.extend(drain(&mut q));
        assert_ne!(seen, (10..30).collect::<Vec<_>>(), "shuffled");
        seen.sort();
        assert_eq!(seen, (10..30).collect::<Vec<_>>());
    }

    #[test]
    fn shuffle_deterministic_for_seed() {
        assert_eq!(drain(&mut q(20, 3, true, Repeat::Off)), drain(&mut q(20, 3, true, Repeat::Off)));
        let other = drain(&mut Queue::new((10..30).collect(), 3, true, Repeat::Off, 43));
        assert_ne!(drain(&mut q(20, 3, true, Repeat::Off)), other);
    }

    #[test]
    fn shuffle_off_returns_to_album_order_at_current() {
        let mut q = q(10, 0, true, Repeat::Off);
        q.advance();
        let here = q.current().unwrap();
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(here));
        assert_eq!(q.peek_next(), (here < 19).then_some(here + 1));
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(here), "turning shuffle on keeps the song playing");
    }

    #[test]
    fn prev_at_start_stays() {
        let mut q = q(3, 0, false, Repeat::All);
        assert_eq!(q.prev(), Some(10));
        q.advance();
        assert_eq!(q.prev(), Some(10));
    }

    #[test]
    fn unplayable_is_skipped() {
        let mut q = q(4, 0, false, Repeat::All);
        q.remove_unplayable(11);
        q.remove_unplayable(13);
        assert_eq!(drain(&mut q)[..4], [12, 10, 12, 10]);
        // the playing song failing: moving on still reaches the next good one
        q.remove_unplayable(q.current().unwrap());
        assert!(drain(&mut q).iter().all(|&i| i == 12 || i == 10) && q.current() != Some(11));
        let mut dead = Queue::new(vec![1, 2], 0, false, Repeat::All, 1);
        dead.remove_unplayable(1);
        dead.remove_unplayable(2);
        assert_eq!((dead.advance(), dead.skip_next(), dead.peek_next()), (None, None, None));
    }

    #[test]
    fn empty_queue() {
        let mut q = Queue::new(vec![], 0, true, Repeat::All, 1);
        assert_eq!((q.current(), q.advance(), q.prev(), q.skip_next()), (None, None, None, None));
    }
}
