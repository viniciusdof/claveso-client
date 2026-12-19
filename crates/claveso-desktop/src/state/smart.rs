use claveso_core::Command;
use claveso_core::protocol::{Id, SmartRules};
use claveso_core::smart::{
    SmartConditionDraft, SmartLimitDraft, SmartRuleDraft, SmartRulesDraft, SmartSortDraft,
};
pub(crate) use claveso_core::smart::{
    SmartField as Field, SmartFieldKind as Kind, SmartLimitKind as LimitKind, SmartOp as Op,
    sort_label_key,
};
use rune::TextEdit;

use super::{AppState, Detail, Modal};

pub(crate) struct ConditionEditor {
    pub(crate) field: Field,
    pub(crate) op: Op,
    pub(crate) value: TextEdit,
    pub(crate) to: TextEdit,
    original_date: Option<i64>,
}

impl Default for ConditionEditor {
    fn default() -> Self {
        let field = Field::Title;
        Self {
            field,
            op: field.default_op(),
            value: TextEdit::default(),
            to: TextEdit::default(),
            original_date: None,
        }
    }
}

pub(crate) enum RuleEditor {
    Group {
        any: bool,
        children: Vec<RuleEditor>,
    },
    Not(Box<RuleEditor>),
    Condition(Box<ConditionEditor>),
}

impl Default for RuleEditor {
    fn default() -> Self {
        Self::Condition(Box::default())
    }
}

pub(crate) use claveso_core::smart::SmartSortDraft as SortEditor;

pub(crate) struct LimitEditor {
    pub(crate) kind: LimitKind,
    pub(crate) tracks: TextEdit,
    pub(crate) duration_ms: TextEdit,
}

impl Default for LimitEditor {
    fn default() -> Self {
        Self {
            kind: LimitKind::None,
            tracks: TextEdit::default(),
            duration_ms: TextEdit::default(),
        }
    }
}

pub(crate) struct SmartEditor {
    pub(crate) id: Option<Id>,
    pub(crate) name: TextEdit,
    pub(crate) matches: RuleEditor,
    pub(crate) sort: Vec<SortEditor>,
    pub(crate) limit: LimitEditor,
    fallback: TextEdit,
}

impl Default for SmartEditor {
    fn default() -> Self {
        Self {
            id: None,
            name: TextEdit::default(),
            matches: RuleEditor::Group {
                any: false,
                children: vec![RuleEditor::default()],
            },
            sort: Vec::new(),
            limit: LimitEditor::default(),
            fallback: TextEdit::default(),
        }
    }
}

impl SmartEditor {
    pub(crate) fn from_rules(id: Option<Id>, rules: &SmartRules) -> Self {
        let draft = SmartRulesDraft::from_protocol(rules);
        let limit = LimitEditor {
            kind: draft.limit.kind,
            tracks: TextEdit::new(&draft.limit.tracks),
            duration_ms: TextEdit::new(&draft.limit.duration_ms),
        };
        Self {
            id,
            name: TextEdit::default(),
            matches: rule_editor_from_draft(&draft.matches),
            sort: draft.sort,
            limit,
            fallback: TextEdit::default(),
        }
    }

    fn raw_node_mut(&mut self, path: &[usize]) -> Option<&mut RuleEditor> {
        find_node(&mut self.matches, path)
    }

    fn group_mut(&mut self, path: &[usize]) -> Option<&mut Vec<RuleEditor>> {
        find_group(&mut self.matches, path)
    }

    pub(crate) fn condition_mut(&mut self, path: &[usize]) -> Option<&mut ConditionEditor> {
        find_condition(&mut self.matches, path)
    }

    pub(crate) fn value_mut(&mut self, path: &[usize], second: bool) -> &mut TextEdit {
        if let Some(condition) = find_condition(&mut self.matches, path) {
            return if second {
                &mut condition.to
            } else {
                &mut condition.value
            };
        }
        &mut self.fallback
    }

    pub(crate) fn add_condition(&mut self, path: &[usize]) {
        if let Some(children) = self.group_mut(path) {
            children.push(RuleEditor::default());
        }
    }

    pub(crate) fn add_group(&mut self, path: &[usize]) {
        if let Some(children) = self.group_mut(path) {
            children.push(RuleEditor::Group {
                any: false,
                children: Vec::new(),
            });
        }
    }

    pub(crate) fn remove(&mut self, path: &[usize]) {
        let Some((&last, parent)) = path.split_last() else {
            return;
        };
        if let Some(children) = self.group_mut(parent)
            && last < children.len()
        {
            children.remove(last);
        }
    }

    pub(crate) fn toggle_any(&mut self, path: &[usize]) {
        if let Some(node) = self.raw_node_mut(path)
            && let RuleEditor::Group { any, .. } = inner_mut(node)
        {
            *any = !*any;
        }
    }

    pub(crate) fn toggle_not(&mut self, path: &[usize]) {
        let Some(node) = self.raw_node_mut(path) else {
            return;
        };
        let taken = std::mem::take(node);
        *node = match taken {
            RuleEditor::Not(inner) => *inner,
            other => RuleEditor::Not(Box::new(other)),
        };
    }

    pub(crate) fn cycle_field(&mut self, path: &[usize]) {
        if let Some(condition) = self.condition_mut(path) {
            condition.field = condition.field.next();
            if !condition.field.ops().contains(&condition.op) {
                condition.op = condition.field.default_op();
            }
        }
    }

    pub(crate) fn cycle_op(&mut self, path: &[usize]) {
        if let Some(condition) = self.condition_mut(path) {
            condition.op = condition.op.next(condition.field.ops());
        }
    }

    pub(crate) fn add_sort(&mut self) {
        self.sort.push(SmartSortDraft {
            by: claveso_core::protocol::SortBy::Title,
            desc: false,
        });
    }

    pub(crate) fn cycle_sort(&mut self, index: usize) {
        if let Some(sort) = self.sort.get_mut(index) {
            sort.cycle();
        }
    }

    pub(crate) fn toggle_sort_desc(&mut self, index: usize) {
        if let Some(sort) = self.sort.get_mut(index) {
            sort.toggle_desc();
        }
    }

    pub(crate) fn remove_sort(&mut self, index: usize) {
        if index < self.sort.len() {
            self.sort.remove(index);
        }
    }

    pub(crate) fn cycle_limit(&mut self) {
        self.limit.kind = match self.limit.kind {
            LimitKind::None => LimitKind::Tracks,
            LimitKind::Tracks => LimitKind::Duration,
            LimitKind::Duration => LimitKind::None,
        };
    }

    pub(crate) fn limit_value(&self) -> &TextEdit {
        match self.limit.kind {
            LimitKind::None | LimitKind::Tracks => &self.limit.tracks,
            LimitKind::Duration => &self.limit.duration_ms,
        }
    }

    pub(crate) fn limit_value_mut(&mut self) -> &mut TextEdit {
        match self.limit.kind {
            LimitKind::None | LimitKind::Tracks => &mut self.limit.tracks,
            LimitKind::Duration => &mut self.limit.duration_ms,
        }
    }

    pub(crate) fn build_rules(&self) -> Result<SmartRules, &'static str> {
        SmartRulesDraft {
            matches: rule_draft_from_editor(&self.matches),
            sort: self.sort.clone(),
            limit: SmartLimitDraft {
                kind: self.limit.kind,
                tracks: self.limit.tracks.text.clone(),
                duration_ms: self.limit.duration_ms.text.clone(),
            },
        }
        .to_protocol()
    }
}

fn rule_editor_from_draft(draft: &SmartRuleDraft) -> RuleEditor {
    match draft {
        SmartRuleDraft::Group { any, children } => RuleEditor::Group {
            any: *any,
            children: children.iter().map(rule_editor_from_draft).collect(),
        },
        SmartRuleDraft::Not(inner) => RuleEditor::Not(Box::new(rule_editor_from_draft(inner))),
        SmartRuleDraft::Condition(condition) => RuleEditor::Condition(Box::new(ConditionEditor {
            field: condition.field,
            op: condition.op,
            value: TextEdit::new(&condition.value),
            to: TextEdit::new(&condition.to),
            original_date: condition.original_date,
        })),
    }
}

fn rule_draft_from_editor(rule: &RuleEditor) -> SmartRuleDraft {
    match rule {
        RuleEditor::Group { any, children } => SmartRuleDraft::Group {
            any: *any,
            children: children.iter().map(rule_draft_from_editor).collect(),
        },
        RuleEditor::Not(inner) => SmartRuleDraft::Not(Box::new(rule_draft_from_editor(inner))),
        RuleEditor::Condition(condition) => {
            SmartRuleDraft::Condition(Box::new(SmartConditionDraft {
                field: condition.field,
                op: condition.op,
                value: condition.value.text.clone(),
                to: condition.to.text.clone(),
                original_date: condition.original_date,
            }))
        }
    }
}

fn find_node<'a>(rule: &'a mut RuleEditor, path: &[usize]) -> Option<&'a mut RuleEditor> {
    let mut node = rule;
    for &index in path {
        node = match inner_mut(node) {
            RuleEditor::Group { children, .. } => children.get_mut(index)?,
            RuleEditor::Condition(_) | RuleEditor::Not(_) => return None,
        };
    }
    Some(node)
}

fn inner_mut(rule: &mut RuleEditor) -> &mut RuleEditor {
    match rule {
        RuleEditor::Not(inner) => inner_mut(inner),
        other => other,
    }
}

fn find_group<'a>(rule: &'a mut RuleEditor, path: &[usize]) -> Option<&'a mut Vec<RuleEditor>> {
    match inner_mut(find_node(rule, path)?) {
        RuleEditor::Group { children, .. } => Some(children),
        RuleEditor::Condition(_) | RuleEditor::Not(_) => None,
    }
}

fn find_condition<'a>(rule: &'a mut RuleEditor, path: &[usize]) -> Option<&'a mut ConditionEditor> {
    match inner_mut(find_node(rule, path)?) {
        RuleEditor::Condition(condition) => Some(condition),
        RuleEditor::Group { .. } | RuleEditor::Not(_) => None,
    }
}

impl AppState {
    pub(crate) fn switch_playlist_type(&mut self, smart: bool) {
        match (self.modal, smart) {
            (Some(Modal::NewPlaylist), true) if self.pending_tracks.is_empty() => {
                let name = std::mem::take(&mut self.playlist_name);
                self.smart = SmartEditor::default();
                self.smart.name = name;
                self.open_modal(Modal::SmartRules);
            }
            (Some(Modal::SmartRules), false) if self.smart.id.is_none() => {
                let name = std::mem::take(&mut self.smart.name);
                self.start_new_playlist(Vec::new());
                self.playlist_name = name;
            }
            _ => {}
        }
    }

    pub(crate) fn start_edit_smart_rules(&mut self, id: Id) {
        let from_detail = match &self.library.detail {
            Detail::Playlist(detail) if detail.playlist.id == id => detail.playlist.rules.clone(),
            _ => None,
        };
        let rules = from_detail.or_else(|| {
            self.library
                .playlists
                .iter()
                .find(|pl| pl.id == id)
                .and_then(|pl| pl.rules.clone())
        });
        let Some(rules) = rules else {
            return;
        };
        self.smart = SmartEditor::from_rules(Some(id), &rules);
        self.open_modal(Modal::SmartRules);
    }

    pub(crate) fn submit_smart(&mut self) {
        let name = self.smart.name.text.trim().to_owned();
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
                self.pending.smart = self.request(command);
                self.smart_error = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use claveso_core::protocol::{
        Condition, DateMatch, IdMatch, Rule, SmartLimit, SmartRules, SortBy, SortKey, TextMatch,
        TextOp,
    };
    use claveso_core::smart::{format_date_ms, parse_date_ms};

    use super::*;

    #[test]
    fn dates_round_trip_as_utc_midnight() {
        assert_eq!(parse_date_ms("1970-01-01"), Some(0));
        assert_eq!(format_date_ms(0), "1970-01-01");
        let leap = parse_date_ms("2024-02-29").unwrap_or_default();
        assert_eq!(format_date_ms(leap), "2024-02-29");
        assert_eq!(parse_date_ms("2023-02-29"), None);
        assert_eq!(parse_date_ms("junk"), None);
        assert_eq!(parse_date_ms("9999999999-01-01"), None);
        assert_eq!(parse_date_ms("9999999999999999999-01-01"), None);
    }

    #[test]
    fn negated_and_nested_conditions_still_build() -> Result<(), &'static str> {
        let mut editor = SmartEditor::default();
        editor.toggle_not(&[0]);
        editor.value_mut(&[0], false).text = "Jazz".to_owned();
        if let Some(condition) = editor.condition_mut(&[0]) {
            condition.field = Field::Genre;
            condition.op = Op::Contains;
        }
        assert_eq!(
            editor.build_rules()?.matches,
            Rule::All(vec![Rule::Not(Box::new(Rule::Where(Condition::Genre(
                TextMatch {
                    op: TextOp::Contains,
                    value: "Jazz".to_owned(),
                }
            ))))])
        );

        editor.toggle_not(&[]);
        editor.add_condition(&[]);
        if let Some(condition) = editor.condition_mut(&[1]) {
            condition.field = Field::Year;
            condition.op = Op::Between;
            condition.value.text = "1960".to_owned();
            condition.to.text = "1969".to_owned();
        }
        editor.toggle_any(&[]);
        let rules = editor.build_rules()?;
        let Rule::Not(inner) = rules.matches else {
            return Err("expected a negated group");
        };
        assert!(matches!(&*inner, Rule::Any(children) if children.len() == 2));
        Ok(())
    }

    #[test]
    fn loaded_rules_survive_an_untouched_edit() -> Result<(), &'static str> {
        let rules = SmartRules {
            matches: Rule::All(vec![
                Rule::Where(Condition::Title(TextMatch {
                    op: TextOp::EndsWith,
                    value: "Live".to_owned(),
                })),
                Rule::Where(Condition::Library(IdMatch::IsNot { value: Id::from(7) })),
                Rule::Where(Condition::AddedAt(DateMatch::Before { at: 0 })),
                Rule::Where(Condition::LastPlayedAt(DateMatch::After {
                    at: 1_700_000_000_001,
                })),
                Rule::Where(Condition::Favorite),
            ]),
            sort: vec![SortKey {
                by: SortBy::Random,
                desc: true,
            }],
            limit: Some(SmartLimit::DurationMs(3_600_000)),
        };
        assert_eq!(
            SmartEditor::from_rules(Some(Id::from(4)), &rules).build_rules()?,
            rules
        );
        Ok(())
    }

    #[test]
    fn top_level_condition_is_wrapped_for_editing() -> Result<(), &'static str> {
        let rules = SmartRules {
            matches: Rule::Where(Condition::Genre(TextMatch {
                op: TextOp::Is,
                value: "Jazz".to_owned(),
            })),
            sort: Vec::new(),
            limit: None,
        };
        let mut editor = SmartEditor::from_rules(None, &rules);
        editor.add_condition(&[]);
        if let Some(condition) = editor.condition_mut(&[1]) {
            condition.field = Field::Year;
            condition.value.text = "1970".to_owned();
        }
        let built = editor.build_rules()?;
        let Rule::All(children) = built.matches else {
            return Err("expected the root to be an all group");
        };
        assert_eq!(children.len(), 2);
        assert_eq!(children[0], rules.matches);
        Ok(())
    }

    #[test]
    fn editing_a_date_changes_the_stored_moment() -> Result<(), &'static str> {
        let at = 1_700_000_000_001;
        let rules = SmartRules {
            matches: Rule::All(vec![Rule::Where(Condition::LastPlayedAt(
                DateMatch::Before { at },
            ))]),
            sort: Vec::new(),
            limit: None,
        };
        let mut editor = SmartEditor::from_rules(None, &rules);
        assert_eq!(editor.build_rules()?, rules);
        if let Some(condition) = editor.condition_mut(&[0]) {
            condition.value = TextEdit::new("2023-11-15");
        }
        let expected_at = parse_date_ms("2023-11-15").unwrap_or_default();
        assert_eq!(
            editor.build_rules()?.matches,
            Rule::All(vec![Rule::Where(Condition::LastPlayedAt(
                DateMatch::Before { at: expected_at }
            ))])
        );
        Ok(())
    }

    #[test]
    fn invalid_values_are_rejected_before_reaching_the_server() {
        let mut editor = SmartEditor::default();
        assert_eq!(editor.build_rules(), Err("common.smart_invalid_value"));
        if let Some(condition) = editor.condition_mut(&[0]) {
            condition.field = Field::Year;
            condition.op = Op::Between;
            condition.value.text = "1970".to_owned();
            condition.to.text = "1960".to_owned();
        }
        assert_eq!(editor.build_rules(), Err("common.smart_invalid_number"));
    }
}
