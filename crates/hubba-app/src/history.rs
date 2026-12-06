//! Back and forward through the places you have been, like a web browser (T-71).
//!
//! The window notes where it is after every frame ([`History::visit`]); any change of
//! place (sidebar, search, a task opened, a Settings section) becomes a step. Going
//! back or forward moves along those steps without adding new ones.

/// How many steps back are kept.
const KEEP: usize = 50;

pub struct History<T> {
    back: Vec<T>,
    forward: Vec<T>,
    here: Option<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
            here: None,
        }
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// Where the window is now. A new place becomes a step and clears "forward".
    pub fn visit(&mut self, place: T) {
        if self.here.as_ref() == Some(&place) {
            return;
        }
        if let Some(old) = self.here.replace(place) {
            self.back.push(old);
            if self.back.len() > KEEP {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    /// The place to go back to, skipping places `ok` says no longer exist.
    pub fn back(&mut self, ok: impl Fn(&T) -> bool) -> Option<T> {
        while let Some(place) = self.back.pop() {
            if ok(&place) && Some(&place) != self.here.as_ref() {
                if let Some(here) = self.here.replace(place.clone()) {
                    self.forward.push(here);
                }
                return Some(place);
            }
        }
        None
    }

    /// The place to go forward to again, skipping places that no longer exist.
    pub fn forward(&mut self, ok: impl Fn(&T) -> bool) -> Option<T> {
        while let Some(place) = self.forward.pop() {
            if ok(&place) && Some(&place) != self.here.as_ref() {
                if let Some(here) = self.here.replace(place.clone()) {
                    self.back.push(here);
                }
                return Some(place);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward_like_a_browser() {
        let mut h = History::default();
        h.visit(1);
        h.visit(2);
        h.visit(2);
        h.visit(3);
        assert_eq!(h.back(|_| true), Some(2));
        assert_eq!(h.back(|_| true), Some(1));
        assert_eq!(h.back(|_| true), None);
        assert_eq!(h.forward(|_| true), Some(2));
        // Going back/forward doesn't add steps: visiting where we are changes nothing.
        h.visit(2);
        assert_eq!(h.forward(|_| true), Some(3));
        assert_eq!(h.forward(|_| true), None);
    }

    #[test]
    fn a_new_place_clears_forward() {
        let mut h = History::default();
        h.visit(1);
        h.visit(2);
        assert_eq!(h.back(|_| true), Some(1));
        h.visit(5);
        assert_eq!(h.forward(|_| true), None);
        assert_eq!(h.back(|_| true), Some(1));
    }

    #[test]
    fn skips_places_that_are_gone() {
        let mut h = History::default();
        for i in 1..=4 {
            h.visit(i);
        }
        assert_eq!(h.back(|&p| p != 3), Some(2));
    }

    #[test]
    fn keeps_a_bounded_number_of_steps() {
        let mut h = History::default();
        for i in 0..200 {
            h.visit(i);
        }
        let mut n = 0;
        while h.back(|_| true).is_some() {
            n += 1;
        }
        assert_eq!(n, KEEP);
    }
}
