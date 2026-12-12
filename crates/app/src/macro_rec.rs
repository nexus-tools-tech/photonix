//! Simple macro recorder (CommandId names).

#[derive(Default)]
pub struct MacroRecorder {
    steps: Vec<String>,
    recording: bool,
}

impl MacroRecorder {
    pub fn start(&mut self) {
        self.steps.clear();
        self.recording = true;
    }

    pub fn record(&mut self, command: &str) {
        if self.recording {
            self.steps.push(command.to_string());
        }
    }

    pub fn stop(&mut self) {
        self.recording = false;
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn steps(&self) -> &[String] {
        &self.steps
    }

    #[allow(dead_code)]
    pub fn play<F>(&self, mut dispatch: F)
    where
        F: FnMut(&str),
    {
        for step in &self.steps {
            dispatch(step);
        }
    }
}
