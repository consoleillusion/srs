//! The replay window of a channel (design book, Transport: replay): the
//! highest counter accepted and which of the 1024 below it were seen, as in
//! `src/protocol/replay.ts`.

/// Size of the window in counters.
pub const REPLAY_WINDOW: u64 = 1024;
const WORDS: usize = (REPLAY_WINDOW / 64) as usize;

/// Which counters a channel has accepted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayWindow {
    highest: Option<u64>,
    /// Bit `i` is set when counter `highest - i` was accepted.
    seen: [u64; WORDS],
}

impl ReplayWindow {
    /// An empty window.
    pub fn new() -> Self {
        Self::default()
    }

    fn bit(&self, offset: u64) -> bool {
        self.seen[(offset / 64) as usize] >> (offset % 64) & 1 == 1
    }

    fn set(&mut self, offset: u64) {
        self.seen[(offset / 64) as usize] |= 1 << (offset % 64);
    }

    fn shift(&mut self, by: u64) {
        if by >= REPLAY_WINDOW {
            self.seen = [0; WORDS];
            return;
        }
        let (words, bits) = ((by / 64) as usize, by % 64);
        for i in (0..WORDS).rev() {
            let low = i.checked_sub(words).map_or(0, |j| self.seen[j]);
            let lower = i.checked_sub(words + 1).map_or(0, |j| self.seen[j]);
            self.seen[i] = if bits == 0 {
                low
            } else {
                low << bits | lower >> (64 - bits)
            };
        }
    }

    /// Whether a counter is new and inside the window. Records nothing.
    pub fn fresh(&self, n: u64) -> bool {
        match self.highest {
            None => true,
            Some(highest) if n > highest => true,
            Some(highest) => highest - n < REPLAY_WINDOW && !self.bit(highest - n),
        }
    }

    /// Record a counter as used. Call only after the message authenticated.
    pub fn accept(&mut self, n: u64) {
        match self.highest {
            Some(highest) if n <= highest => {
                if highest - n < REPLAY_WINDOW {
                    self.set(highest - n);
                }
            }
            previous => {
                self.shift(previous.map_or(REPLAY_WINDOW, |highest| n - highest));
                self.set(0);
                self.highest = Some(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_repeats_and_old_counters() {
        let mut window = ReplayWindow::new();
        assert!(window.fresh(0));
        window.accept(0);
        assert!(!window.fresh(0));
        window.accept(5);
        assert!(window.fresh(3) && !window.fresh(5));
        window.accept(3);
        assert!(!window.fresh(3));
        window.accept(5 + REPLAY_WINDOW);
        assert!(!window.fresh(5) && window.fresh(6) && !window.fresh(5 + REPLAY_WINDOW));
    }

    #[test]
    fn shifts_across_words() {
        let mut window = ReplayWindow::new();
        window.accept(10);
        window.accept(10 + 70);
        assert!(!window.fresh(10) && window.fresh(11) && !window.fresh(80));
        window.accept(80 + 129);
        assert!(!window.fresh(10) && !window.fresh(80) && window.fresh(81));
    }
}
