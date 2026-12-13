//! Iambic paddle timing (modes A and B). Pure logic over a caller-supplied
//! clock: it says whether the key would be down; it has no way to key anything.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    A,
    /// Sends one further opposite element after a squeeze is released.
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    Dit,
    Dah,
}

impl Element {
    fn other(self) -> Element {
        match self {
            Element::Dit => Element::Dah,
            Element::Dah => Element::Dit,
        }
    }
}

#[derive(Debug)]
pub struct Iambic {
    mode: Mode,
    dit_us: u64,
    dit: bool,
    dah: bool,
    /// Element in progress: kind, key-up time, end of the following space.
    current: Option<(Element, u64, u64)>,
    /// The opposite paddle was pressed during this element.
    memory: bool,
}

impl Iambic {
    /// `wpm` is held to 5-60.
    pub fn new(mode: Mode, wpm: f64) -> Iambic {
        let wpm = if wpm.is_finite() { wpm.clamp(5.0, 60.0) } else { 20.0 };
        Iambic {
            mode,
            dit_us: (1_200_000.0 / wpm) as u64,
            dit: false,
            dah: false,
            current: None,
            memory: false,
        }
    }

    fn pressed(&self, e: Element) -> bool {
        match e {
            Element::Dit => self.dit,
            Element::Dah => self.dah,
        }
    }

    fn start(&mut self, element: Element, at: u64) {
        let length = if element == Element::Dit { self.dit_us } else { 3 * self.dit_us };
        self.current = Some((element, at + length, at + length + self.dit_us));
        // A squeeze already held counts towards the next element in mode B.
        self.memory = self.mode == Mode::B && self.pressed(element.other()) && self.pressed(element);
    }

    /// Brings the state up to `now_us` and returns whether the key is down.
    pub fn poll(&mut self, now_us: u64) -> bool {
        while let Some((element, _, end)) = self.current {
            if now_us < end {
                break;
            }
            let next = if self.memory || self.pressed(element.other()) {
                Some(element.other())
            } else {
                self.pressed(element).then_some(element)
            };
            self.current = None;
            self.memory = false;
            match next {
                Some(n) => self.start(n, end),
                None => break,
            }
        }
        self.current.is_some_and(|(_, up, _)| now_us < up)
    }

    /// Reports the paddle contacts at `now_us`.
    pub fn paddles(&mut self, dit: bool, dah: bool, now_us: u64) {
        self.poll(now_us);
        if let Some((element, _, _)) = self.current {
            let other_pressed = match element {
                Element::Dit => dah && !self.dah,
                Element::Dah => dit && !self.dit,
            };
            self.memory |= other_pressed;
        }
        (self.dit, self.dah) = (dit, dah);
        if self.current.is_none() {
            if dit {
                self.start(Element::Dit, now_us);
            } else if dah {
                self.start(Element::Dah, now_us);
            }
        }
    }

    /// Drops everything at once, as for STOP.
    pub fn reset(&mut self) {
        (self.dit, self.dah, self.current, self.memory) = (false, false, None, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIT: u64 = 60_000; // 20 wpm

    /// The elements keyed, from samples taken every millisecond.
    fn run(mode: Mode, changes: &[(u64, bool, bool)]) -> String {
        let mut k = Iambic::new(mode, 20.0);
        let mut changes = changes.iter().peekable();
        let (mut out, mut down_since) = (String::new(), None);
        for t in (0..3_000_000).step_by(1000) {
            while let Some(&&(at, dit, dah)) = changes.peek() {
                if at > t {
                    break;
                }
                k.paddles(dit, dah, at);
                changes.next();
            }
            match (k.poll(t), down_since) {
                (true, None) => down_since = Some(t),
                (false, Some(from)) => {
                    out.push(if t - from > 2 * DIT { '-' } else { '.' });
                    down_since = None;
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn repeats_alternates_and_remembers() {
        assert_eq!(run(Mode::A, &[(0, true, false), (5 * DIT, false, false)]), "...");
        assert_eq!(run(Mode::A, &[(0, false, true), (DIT, false, false)]), "-");
        // Tap the other paddle during a dah: the dit is remembered.
        assert_eq!(run(Mode::A, &[(0, false, true), (DIT, true, true), (2 * DIT, false, false)]), "-.");
        // Squeeze released during the dah that follows a dit.
        let squeeze = [(0, true, false), (10_000, true, true), (3 * DIT, false, false)];
        assert_eq!(run(Mode::A, &squeeze), ".-");
        assert_eq!(run(Mode::B, &squeeze), ".-.");
        let mut k = Iambic::new(Mode::A, 20.0);
        k.paddles(true, false, 0);
        assert!(k.poll(1000));
        k.reset();
        assert!(!k.poll(2000));
    }
}
