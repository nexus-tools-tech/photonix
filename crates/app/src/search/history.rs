//! Find/replace query history.

use std::collections::VecDeque;

const MAX_HISTORY: usize = 20;

#[derive(Debug, Clone, Default)]
pub struct SearchHistory {
    pub find: VecDeque<String>,
    pub replace: VecDeque<String>,
}

impl SearchHistory {
    pub fn push_find(&mut self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.find.retain(|s| s != q);
        self.find.push_front(q.to_string());
        while self.find.len() > MAX_HISTORY {
            self.find.pop_back();
        }
    }

    pub fn push_replace(&mut self, text: &str) {
        let q = text.trim();
        if q.is_empty() {
            return;
        }
        self.replace.retain(|s| s != q);
        self.replace.push_front(q.to_string());
        while self.replace.len() > MAX_HISTORY {
            self.replace.pop_back();
        }
    }

    pub fn from_settings(find: Vec<String>, replace: Vec<String>) -> Self {
        Self {
            find: find.into_iter().collect(),
            replace: replace.into_iter().collect(),
        }
    }

    pub fn into_settings(self) -> (Vec<String>, Vec<String>) {
        (
            self.find.into_iter().collect(),
            self.replace.into_iter().collect(),
        )
    }
}
