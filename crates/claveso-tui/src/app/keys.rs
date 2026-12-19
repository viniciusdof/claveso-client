use claveso_core::Command;
use opentui::prelude::*;

use super::TuiApp;
use crate::input::{self, KEYMAP, TERMINAL_KEYMAP};
use crate::state::{Focus, Modal, Overlay, Popover, SignInForm};

impl TuiApp {
    pub(super) fn handle_key(&self, cx: &mut Cx<'_>, key: &KeyEvent) {
        if self.is_text_input_focused() {
            return;
        }
        let overlay = self.state.borrow().overlay();
        match overlay {
            Some(_) if key.matches("escape") => self.with_state(|s| {
                s.close_overlay();
            }),
            Some(Overlay::Modal(Modal::Help)) if key.matches("?") => {
                self.with_state(|s| s.modal = None);
            }
            Some(Overlay::Modal(_)) => {}
            Some(Overlay::Popover(popover)) => {
                if popover == Popover::Queue && key.matches("d") {
                    if let Some(index) = self.selected_overlay_row().and_then(|r| r.queue_index) {
                        self.with_state(|s| s.dispatch(Command::RemoveFromQueue { index }));
                    }
                } else if let Some(action) = input::lookup(KEYMAP, key) {
                    self.with_state(|s| {
                        input::run_global(s, action);
                    });
                }
            }
            None => {
                if let Some(action) = input::lookup(KEYMAP, key) {
                    let mut handled = false;
                    self.with_state(|s| handled = input::run_global(s, action));
                    if !handled {
                        self.run_terminal(cx, action);
                    }
                } else if let Some(action) = input::lookup(TERMINAL_KEYMAP, key) {
                    self.run_terminal(cx, action);
                }
            }
        }
    }

    pub(super) fn handle_key_capture(&self, cx: &mut Cx<'_>, key: &KeyEvent) {
        if key.matches("ctrl+c") {
            cx.stop_propagation();
            cx.quit();
            return;
        }
        if !self.is_text_input_focused() {
            return;
        }
        if key.matches("escape") {
            cx.stop_propagation();
            self.with_state(|s| {
                if s.modal == Some(Modal::SmartPrompt) {
                    s.cancel_smart_prompt();
                } else if !s.close_overlay() {
                    s.focus = Focus::Main;
                }
            });
            return;
        }
        let modal = self.state.borrow().modal;
        if modal == Some(Modal::Invite) && key.matches("tab") {
            cx.stop_propagation();
            self.with_state(crate::state::AppState::cycle_invite_role);
            return;
        }
        let signing_in = modal == Some(Modal::SignIn);
        if signing_in && (key.matches("tab") || key.matches("shift+tab")) {
            cx.stop_propagation();
            self.cycle_sign_in_field(key.matches("shift+tab"));
        }
    }

    fn cycle_sign_in_field(&self, backwards: bool) {
        let fields = self.widgets.overlay.inputs();
        let current = self
            .app
            .focused()
            .and_then(|f| fields.iter().position(|input| f.is(*input)))
            .unwrap_or(0);
        let next = if backwards {
            (current + fields.len() - 1) % fields.len()
        } else {
            (current + 1) % fields.len()
        };
        self.app.focus(fields[next]);
    }

    pub(super) fn submit_sign_in(&self) {
        let o = &self.widgets.overlay;
        let form = SignInForm {
            url: o.url.value(),
            user: o.user.value(),
            pass: o.pass.value(),
            label: o.label.value(),
        };
        let mut accepted = false;
        self.with_state(|s| accepted = s.submit_sign_in(form));
        if accepted {
            o.pass.set_value("");
        }
    }

    pub(crate) fn is_text_input_focused(&self) -> bool {
        self.app.focused().is_some_and(|focused| {
            self.widgets
                .text_inputs()
                .iter()
                .any(|input| focused.is(*input))
        })
    }
}
