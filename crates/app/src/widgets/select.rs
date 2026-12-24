//! Which rows of a list are selected, the way Windows lists work: a click selects one row,
//! Ctrl+click adds or removes a row, Shift+click selects the range from the last plain click,
//! Shift+arrows extend it, Ctrl+A takes every row. Right-clicking a selected row keeps the
//! selection (its menu acts on all of them); right-clicking another row selects just that one.
//! Shared by every table and the process list, so they all behave the same.
//!
//! Rows are kept by key (a process id, a service name), so the selection follows them when the
//! list re-sorts; a key whose row has gone is simply not shown.

/// The selected rows' keys, plus the row ranges start from (`anchor`) and the one the keyboard is
/// on (`cursor`).
#[derive(Clone, Debug, PartialEq)]
pub struct Selection<K> {
    items: Vec<K>,
    anchor: Option<K>,
    cursor: Option<K>,
}

impl<K> Default for Selection<K> {
    fn default() -> Self {
        Self { items: Vec::new(), anchor: None, cursor: None }
    }
}

impl<K: Clone + PartialEq> Selection<K> {
    pub fn contains(&self, k: &K) -> bool {
        self.items.contains(k)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The row the keyboard is on (the last one clicked or moved to).
    pub fn cursor(&self) -> Option<&K> {
        self.cursor.as_ref()
    }

    /// Just `k`, as after a plain click.
    pub fn only(k: K) -> Self {
        Self { items: vec![k.clone()], anchor: Some(k.clone()), cursor: Some(k) }
    }

    /// A left click on row `i` of `len`, with Ctrl (`toggle`) or Shift (`range`) held.
    pub fn click(&mut self, i: usize, toggle: bool, range: bool, len: usize, key: impl Fn(usize) -> K) {
        let k = key(i);
        if range {
            self.range_to(i, len, &key);
        } else if toggle {
            match self.items.iter().position(|x| *x == k) {
                Some(p) => {
                    self.items.remove(p);
                }
                None => self.items.push(k.clone()),
            }
            self.anchor = Some(k.clone());
        } else {
            self.items = vec![k.clone()];
            self.anchor = Some(k.clone());
        }
        self.cursor = Some(k);
    }

    /// A right click on row `i`: inside the selection it stays; elsewhere that row alone.
    pub fn secondary(&mut self, i: usize, key: impl Fn(usize) -> K) {
        let k = key(i);
        if !self.contains(&k) {
            *self = Self::only(k);
        } else {
            self.cursor = Some(k);
        }
    }

    /// The keyboard moved to row `i`; with Shift the range from the anchor grows or shrinks.
    pub fn moved(&mut self, i: usize, extend: bool, len: usize, key: impl Fn(usize) -> K) {
        if extend {
            self.range_to(i, len, &key);
            self.cursor = Some(key(i));
        } else {
            *self = Self::only(key(i));
        }
    }

    pub fn all(&mut self, len: usize, key: impl Fn(usize) -> K) {
        self.items = (0..len).map(&key).collect();
        if self.anchor.is_none() && len > 0 {
            self.anchor = Some(key(0));
        }
    }

    /// The selected rows' positions among `len` rows, top to bottom.
    pub fn indices(&self, len: usize, key: impl Fn(usize) -> K) -> Vec<usize> {
        (0..len).filter(|&i| self.contains(&key(i))).collect()
    }

    /// Position of the keyboard's row among `len` rows, if it's still there.
    pub fn cursor_index(&self, len: usize, key: impl Fn(usize) -> K) -> Option<usize> {
        let c = self.cursor.as_ref()?;
        (0..len).find(|&i| key(i) == *c)
    }

    /// Selects anchor..=`i` (the anchor is kept; with none, or a gone one, it becomes `i`).
    fn range_to(&mut self, i: usize, len: usize, key: &impl Fn(usize) -> K) {
        let from = self.anchor.as_ref().and_then(|a| (0..len).find(|&j| key(j) == *a));
        let from = match from {
            Some(f) => f,
            None => {
                self.anchor = Some(key(i));
                i
            }
        };
        let (lo, hi) = if from <= i { (from, i) } else { (i, from) };
        self.items = (lo..=hi).map(key).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::Selection;

    fn keys(i: usize) -> u32 {
        [10, 20, 30, 40, 50][i]
    }

    // Shift+click after a re-sort must take the rows now between the two, not the old positions
    // (the anchor is a row, not an index).
    #[test]
    fn range_follows_rows_after_reorder() {
        let mut s = Selection::default();
        s.click(1, false, false, 5, keys); // 20
        let resorted = |i: usize| [50, 40, 30, 20, 10][i];
        s.click(0, false, true, 5, resorted); // 50 ..= 20 in the new order
        assert_eq!(s.indices(5, resorted), vec![0, 1, 2, 3]);
    }

    // Right-clicking inside a selection must keep it (the menu acts on all); a right click
    // outside replaces it, as in Explorer.
    #[test]
    fn right_click_keeps_or_replaces() {
        let mut s = Selection::default();
        s.click(0, false, false, 5, keys);
        s.click(2, false, true, 5, keys); // 10,20,30
        s.secondary(1, keys);
        assert_eq!(s.len(), 3);
        s.secondary(4, keys);
        assert_eq!(s.indices(5, keys), vec![4]);
    }

    // Shift+↑ past the anchor must shrink and then flip the range, not keep growing.
    #[test]
    fn shift_arrows_flip_around_anchor() {
        let mut s = Selection::default();
        s.click(2, false, false, 5, keys);
        s.moved(3, true, 5, keys);
        s.moved(2, true, 5, keys);
        s.moved(1, true, 5, keys);
        assert_eq!(s.indices(5, keys), vec![1, 2]);
    }
}
