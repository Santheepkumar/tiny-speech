use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationState {
    Idle,
    Listening,
    Transcribing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    PushToTalk,
    Toggle,
    Both,
}

impl Default for TriggerMode {
    fn default() -> Self {
        Self::Both
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateAction {
    StartRecording,
    StopAndTranscribe,
    NoOp,
}

/// Pure, thread-safe state machine for dictation lifecycle, cancellation, and paste-loop prevention.
pub struct DictationStateMachine {
    state: DictationState,
    is_pasting: AtomicBool,
    stop_requested: AtomicBool,
    cancel_requested: AtomicBool,
    session_id: AtomicU64,
    active_hold: bool,
}

impl Default for DictationStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl DictationStateMachine {
    pub fn new() -> Self {
        Self {
            state: DictationState::Idle,
            is_pasting: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            cancel_requested: AtomicBool::new(false),
            session_id: AtomicU64::new(0),
            active_hold: false,
        }
    }

    pub fn state(&self) -> DictationState {
        self.state
    }

    pub fn is_pasting(&self) -> bool {
        self.is_pasting.load(Ordering::SeqCst)
    }

    pub fn set_pasting(&self, pasting: bool) {
        self.is_pasting.store(pasting, Ordering::SeqCst);
    }

    pub fn begin_session(&mut self) -> u64 {
        self.stop_requested.store(false, Ordering::SeqCst);
        self.cancel_requested.store(false, Ordering::SeqCst);
        self.session_id.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn request_stop(&self) {
        self.stop_requested.store(true, Ordering::SeqCst);
    }

    pub fn is_stop_requested(&self) -> bool {
        self.stop_requested.load(Ordering::SeqCst)
    }

    /// Immediately cancel the active Listening or Transcribing session and return to Idle.
    pub fn request_cancel(&mut self) -> u64 {
        self.cancel_requested.store(true, Ordering::SeqCst);
        self.stop_requested.store(true, Ordering::SeqCst);
        self.state = DictationState::Idle;
        self.active_hold = false;
        self.session_id.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn is_session_active(&self, id: u64) -> bool {
        self.session_id.load(Ordering::SeqCst) == id
            && !self.cancel_requested.load(Ordering::SeqCst)
    }

    /// Handle a global shortcut key-down event.
    pub fn on_key_down(&mut self, mode: TriggerMode) -> StateAction {
        if self.is_pasting() {
            return StateAction::NoOp;
        }
        match (self.state, mode) {
            (DictationState::Idle, TriggerMode::PushToTalk | TriggerMode::Both) => {
                self.state = DictationState::Listening;
                self.active_hold = true;
                self.stop_requested.store(false, Ordering::SeqCst);
                self.cancel_requested.store(false, Ordering::SeqCst);
                StateAction::StartRecording
            }
            (DictationState::Idle, TriggerMode::Toggle) => {
                self.state = DictationState::Listening;
                self.active_hold = false;
                self.stop_requested.store(false, Ordering::SeqCst);
                self.cancel_requested.store(false, Ordering::SeqCst);
                StateAction::StartRecording
            }
            (DictationState::Listening, TriggerMode::Toggle | TriggerMode::Both) => {
                self.state = DictationState::Transcribing;
                self.active_hold = false;
                self.stop_requested.store(true, Ordering::SeqCst);
                StateAction::StopAndTranscribe
            }
            _ => StateAction::NoOp,
        }
    }

    /// Handle a global shortcut key-up event.
    pub fn on_key_up(&mut self, mode: TriggerMode, held_long_enough: bool) -> StateAction {
        if self.state != DictationState::Listening {
            self.active_hold = false;
            return StateAction::NoOp;
        }
        match mode {
            TriggerMode::PushToTalk => {
                self.state = DictationState::Transcribing;
                self.active_hold = false;
                self.stop_requested.store(true, Ordering::SeqCst);
                StateAction::StopAndTranscribe
            }
            TriggerMode::Both if self.active_hold && held_long_enough => {
                self.state = DictationState::Transcribing;
                self.active_hold = false;
                self.stop_requested.store(true, Ordering::SeqCst);
                StateAction::StopAndTranscribe
            }
            TriggerMode::Both => {
                self.active_hold = false;
                StateAction::NoOp
            }
            TriggerMode::Toggle => StateAction::NoOp,
        }
    }

    /// Transition from Transcribing back to Idle only if `id` is still the active session.
    pub fn finish_transcribing_session(&mut self, id: u64) {
        if self.session_id.load(Ordering::SeqCst) == id {
            self.state = DictationState::Idle;
            self.active_hold = false;
            self.stop_requested.store(false, Ordering::SeqCst);
        }
    }

    /// Transition from Transcribing back to Idle once transcription & paste finish.
    pub fn finish_transcribing(&mut self) {
        self.state = DictationState::Idle;
        self.active_hold = false;
        self.stop_requested.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_push_to_talk_lifecycle() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.state(), DictationState::Idle);
        assert_eq!(sm.on_key_down(TriggerMode::PushToTalk), StateAction::StartRecording);
        assert_eq!(sm.state(), DictationState::Listening);
        assert_eq!(sm.on_key_up(TriggerMode::PushToTalk, true), StateAction::StopAndTranscribe);
        assert_eq!(sm.state(), DictationState::Transcribing);
        assert!(sm.is_stop_requested());
        sm.finish_transcribing();
        assert_eq!(sm.state(), DictationState::Idle);
    }

    #[test]
    fn positive_toggle_lifecycle() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.on_key_down(TriggerMode::Toggle), StateAction::StartRecording);
        assert_eq!(sm.on_key_up(TriggerMode::Toggle, true), StateAction::NoOp);
        assert_eq!(sm.state(), DictationState::Listening);
        assert_eq!(sm.on_key_down(TriggerMode::Toggle), StateAction::StopAndTranscribe);
        assert_eq!(sm.state(), DictationState::Transcribing);
    }

    #[test]
    fn positive_both_mode_tap_then_press() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.on_key_down(TriggerMode::Both), StateAction::StartRecording);
        assert_eq!(sm.on_key_up(TriggerMode::Both, false), StateAction::NoOp);
        assert_eq!(sm.state(), DictationState::Listening);
        assert_eq!(sm.on_key_down(TriggerMode::Both), StateAction::StopAndTranscribe);
        assert_eq!(sm.state(), DictationState::Transcribing);
    }

    #[test]
    fn positive_cancel_invalidates_active_session_immediately() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.on_key_down(TriggerMode::Toggle), StateAction::StartRecording);
        let id = sm.begin_session();
        assert!(sm.is_session_active(id));
        assert_eq!(sm.on_key_down(TriggerMode::Toggle), StateAction::StopAndTranscribe);
        assert_eq!(sm.state(), DictationState::Transcribing);

        let new_id = sm.request_cancel();
        assert_ne!(new_id, id);
        assert!(!sm.is_session_active(id));
        assert_eq!(sm.state(), DictationState::Idle);
    }

    #[test]
    fn negative_stale_finish_does_not_clobber_newer_session() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.on_key_down(TriggerMode::Toggle), StateAction::StartRecording);
        let old_id = sm.begin_session();
        let _ = sm.request_cancel();

        assert_eq!(sm.on_key_down(TriggerMode::Toggle), StateAction::StartRecording);
        let active_id = sm.begin_session();
        assert!(sm.is_session_active(active_id));

        // Old worker finishing must not reset the new Listening session
        sm.finish_transcribing_session(old_id);
        assert_eq!(sm.state(), DictationState::Listening);
    }

    #[test]
    fn negative_ignores_key_up_while_idle_and_key_down_while_transcribing() {
        let mut sm = DictationStateMachine::new();
        assert_eq!(sm.on_key_up(TriggerMode::PushToTalk, true), StateAction::NoOp);
        assert_eq!(sm.on_key_down(TriggerMode::PushToTalk), StateAction::StartRecording);
        assert_eq!(sm.on_key_up(TriggerMode::PushToTalk, true), StateAction::StopAndTranscribe);
        assert_eq!(sm.on_key_down(TriggerMode::PushToTalk), StateAction::NoOp);
        assert_eq!(sm.state(), DictationState::Transcribing);
    }

    #[test]
    fn negative_blocks_reentry_while_pasting() {
        let mut sm = DictationStateMachine::new();
        sm.set_pasting(true);
        assert_eq!(sm.on_key_down(TriggerMode::Both), StateAction::NoOp);
        assert_eq!(sm.state(), DictationState::Idle);
        sm.set_pasting(false);
        assert_eq!(sm.on_key_down(TriggerMode::Both), StateAction::StartRecording);
    }
}
