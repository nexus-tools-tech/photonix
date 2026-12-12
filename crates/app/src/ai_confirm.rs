//! GPUI modal for workspace AI file confirmation (checkbox list).

use photonix_i18n::t;

#[derive(Debug, Clone)]
pub struct AiFileConfirmState {
    pub paths: Vec<String>,
    pub selected: Vec<bool>,
    pub max_files: usize,
}

impl AiFileConfirmState {
    pub fn new(paths: Vec<String>, max_files: usize) -> Self {
        let selected = vec![true; paths.len()];
        Self {
            paths,
            selected,
            max_files,
        }
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some(slot) = self.selected.get_mut(index) {
            *slot = !*slot;
        }
    }

    pub fn select_all(&mut self) {
        for slot in &mut self.selected {
            *slot = true;
        }
    }

    pub fn selected_indices(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter_map(|(i, on)| (*on).then_some(i))
            .take(self.max_files)
            .collect()
    }

    pub fn title(&self) -> String {
        t("dialog.ai.files_confirm")
    }

    pub fn hint(&self) -> String {
        t("dialog.ai.files_hint")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_max_files() {
        let mut state = AiFileConfirmState::new(vec!["a".into(), "b".into(), "c".into()], 2);
        state.selected[2] = false;
        assert_eq!(state.selected_indices(), vec![0, 1]);
    }
}
