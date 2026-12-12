use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    anchor: usize,
    head: usize,
}

impl Selection {
    pub fn cursor(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub fn new(start: usize, end: usize) -> Self {
        Self {
            anchor: start,
            head: end,
        }
    }

    pub fn range(self) -> Range<usize> {
        if self.anchor <= self.head {
            self.anchor..self.head
        } else {
            self.head..self.anchor
        }
    }

    pub fn head(self) -> usize {
        self.head
    }

    pub fn anchor(self) -> usize {
        self.anchor
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Debug, Clone)]
pub struct SelectionSet {
    cursors: Vec<Selection>,
}

impl SelectionSet {
    pub fn single(offset: usize) -> Self {
        Self {
            cursors: vec![Selection::cursor(offset)],
        }
    }

    pub fn primary(&self) -> Selection {
        self.cursors
            .first()
            .copied()
            .unwrap_or(Selection::cursor(0))
    }

    pub fn all(&self) -> &[Selection] {
        &self.cursors
    }

    pub fn add_cursor(&mut self, offset: usize) {
        self.cursors.push(Selection::cursor(offset));
    }

    pub fn set_primary(&mut self, selection: Selection) {
        if let Some(first) = self.cursors.first_mut() {
            *first = selection;
        } else {
            self.cursors.push(selection);
        }
    }

    pub fn clamp(&mut self, len: usize) {
        for c in &mut self.cursors {
            let head = c.head().min(len);
            *c = Selection::cursor(head);
        }
    }

    pub fn replace_all(&mut self, cursors: Vec<Selection>) {
        self.cursors = if cursors.is_empty() {
            vec![Selection::cursor(0)]
        } else {
            cursors
        };
    }
}
