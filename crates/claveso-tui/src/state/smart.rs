use claveso_core::Command;
use claveso_core::protocol::Id;
pub(crate) use claveso_core::smart::SmartEditor;

use super::{AppState, Detail, Modal};
pub(crate) use claveso_core::smart::{
    SmartConditionDraft as ConditionEditor, SmartFieldKind as Kind, SmartLimitKind as LimitKind,
    SmartOp as Op, SmartRuleDraft as RuleEditor, sort_label_key,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SmartPromptKind {
    Name,
    ConditionValue { path: Vec<usize>, second: bool },
    Limit,
}

impl SmartPromptKind {
    pub(crate) const fn label_key(&self) -> &'static str {
        match self {
            Self::Name => "common.playlist_name",
            Self::ConditionValue { second: true, .. } => "common.smart_to",
            Self::ConditionValue { .. } | Self::Limit => "common.smart_value",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SmartAction {
    New,
    Edit(Id),
    ToggleAny(Vec<usize>),
    ToggleNot(Vec<usize>),
    AddCondition(Vec<usize>),
    AddGroup(Vec<usize>),
    Remove(Vec<usize>),
    CycleField(Vec<usize>),
    CycleOp(Vec<usize>),
    EditConditionValue { path: Vec<usize>, second: bool },
    EditName,
    AddSort,
    CycleSort(usize),
    ToggleSortDesc(usize),
    RemoveSort(usize),
    CycleLimit,
    EditLimit,
    Submit,
}

impl AppState {
    fn clear_smart_request(&mut self) {
        self.pending.smart = None;
        self.smart_prompt = None;
        self.smart_error = None;
    }

    pub(crate) fn apply_smart_action(&mut self, action: SmartAction) {
        self.data_version = self.data_version.wrapping_add(1);
        match action {
            SmartAction::New => {
                self.clear_smart_request();
                self.smart = SmartEditor::default();
                self.modal = Some(Modal::SmartRules);
            }
            SmartAction::Edit(id) => self.start_edit_smart_rules(id),
            SmartAction::ToggleAny(path) => self.smart.toggle_any(&path),
            SmartAction::ToggleNot(path) => self.smart.toggle_not(&path),
            SmartAction::AddCondition(path) => self.smart.add_condition(&path),
            SmartAction::AddGroup(path) => self.smart.add_group(&path),
            SmartAction::Remove(path) => self.smart.remove(&path),
            SmartAction::CycleField(path) => self.smart.cycle_field(&path),
            SmartAction::CycleOp(path) => self.smart.cycle_op(&path),
            SmartAction::EditConditionValue { path, second } => {
                self.smart_prompt = Some(SmartPromptKind::ConditionValue { path, second });
                self.modal = Some(Modal::SmartPrompt);
            }
            SmartAction::EditName => {
                self.smart_prompt = Some(SmartPromptKind::Name);
                self.modal = Some(Modal::SmartPrompt);
            }
            SmartAction::AddSort => self.smart.add_sort(),
            SmartAction::CycleSort(index) => self.smart.cycle_sort(index),
            SmartAction::ToggleSortDesc(index) => self.smart.toggle_sort_desc(index),
            SmartAction::RemoveSort(index) => self.smart.remove_sort(index),
            SmartAction::CycleLimit => self.smart.cycle_limit(),
            SmartAction::EditLimit => {
                self.smart_prompt = Some(SmartPromptKind::Limit);
                self.modal = Some(Modal::SmartPrompt);
            }
            SmartAction::Submit => self.submit_smart(),
        }
    }

    fn start_edit_smart_rules(&mut self, id: Id) {
        self.clear_smart_request();
        let from_detail = match &self.library.detail {
            Detail::Playlist(detail) if detail.playlist.id == id => detail.playlist.rules.clone(),
            _ => None,
        };
        let rules = from_detail.or_else(|| {
            self.library
                .playlists
                .iter()
                .find(|playlist| playlist.id == id)
                .and_then(|playlist| playlist.rules.clone())
        });
        let Some(rules) = rules else {
            return;
        };
        self.smart = SmartEditor::from_rules(Some(id), &rules);
        self.modal = Some(Modal::SmartRules);
    }

    fn submit_smart(&mut self) {
        let name = self.smart.name.trim().to_owned();
        if self.smart.id.is_none() && name.is_empty() {
            self.smart_error = Some(self.locale().t("common.playlist_name_required").to_string());
            return;
        }
        match self.smart.build_rules() {
            Err(key) => {
                self.smart_error = Some(self.locale().t(key).to_string());
            }
            Ok(rules) => {
                let command = match self.smart.id {
                    Some(id) => Command::SetPlaylistRules { id, rules },
                    None => Command::CreateSmartPlaylist { name, rules },
                };
                self.pending.smart = Some(self.request(command));
                self.smart_error = None;
            }
        }
    }

    pub(crate) fn smart_prompt_field(&self) -> (&'static str, String) {
        let Some(prompt) = &self.smart_prompt else {
            return ("common.smart_value", String::new());
        };
        let value = match prompt {
            SmartPromptKind::Name => self.smart.name.clone(),
            SmartPromptKind::ConditionValue { path, second } => self
                .smart
                .condition_value(path, *second)
                .unwrap_or_default(),
            SmartPromptKind::Limit => self.smart.limit_value().to_owned(),
        };
        (prompt.label_key(), value)
    }

    pub(crate) fn submit_smart_prompt(&mut self, value: &str) {
        self.data_version = self.data_version.wrapping_add(1);
        let Some(prompt) = self.smart_prompt.take() else {
            self.modal = Some(Modal::SmartRules);
            return;
        };
        match prompt {
            SmartPromptKind::Name => value.clone_into(&mut self.smart.name),
            SmartPromptKind::ConditionValue { path, second } => {
                value.clone_into(self.smart.value_mut(&path, second));
            }
            SmartPromptKind::Limit => value.clone_into(self.smart.limit_value_mut()),
        }
        self.modal = Some(Modal::SmartRules);
        self.smart_error = None;
    }

    pub(crate) fn cancel_smart_prompt(&mut self) {
        self.data_version = self.data_version.wrapping_add(1);
        self.smart_prompt = None;
        self.modal = Some(Modal::SmartRules);
    }

    pub(crate) fn finish_smart_update(&mut self, request_id: claveso_core::RequestId) {
        if self.pending.smart.take_if(|id| *id == request_id).is_some() {
            self.smart = SmartEditor::default();
            self.smart_prompt = None;
            self.smart_error = None;
            if self.modal == Some(Modal::SmartRules) {
                self.modal = None;
            }
        }
    }

    pub(crate) fn fail_smart_request(
        &mut self,
        request_id: Option<claveso_core::RequestId>,
        error: &claveso_core::CoreError,
    ) -> bool {
        if request_id.is_none() || request_id != self.pending.smart {
            return false;
        }
        self.pending.smart = None;
        self.smart_error = Some(error.message(self.locale()));
        true
    }

    pub(crate) fn reset_smart(&mut self) {
        self.smart = SmartEditor::default();
        self.smart_prompt = None;
        self.smart_error = None;
        self.pending.smart = None;
        if matches!(self.modal, Some(Modal::SmartRules | Modal::SmartPrompt)) {
            self.modal = None;
        }
    }
}
