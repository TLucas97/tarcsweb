use crate::{protocol::SeqEvent, shell::Desktop};

impl Desktop {
    // The transcript owns the queue. Keep the shell's composer hooks until its call sites are removed.
    pub(crate) fn reset_composer_queue(&mut self) {}

    pub(crate) fn observe_composer_event(&mut self, _: &SeqEvent) {}
}
