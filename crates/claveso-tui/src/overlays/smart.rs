use claveso_core::i18n::Locale;

use super::OverlayView;
use crate::screens::{Action, Row};
use crate::state::AppState;
use crate::state::smart::{Kind, LimitKind, Op, RuleEditor, SmartAction, sort_label_key};

pub(super) fn rules(state: &AppState) -> OverlayView {
    let l = state.locale();
    let editor = &state.smart;
    let title = if editor.id.is_some() {
        l.t("common.smart_edit")
    } else {
        l.t("common.smart_new")
    };
    let mut rows = Vec::new();
    if let Some(error) = &state.smart_error {
        rows.push(Row::new(format!("⚠ {error}"), "", Action::None));
    }
    if editor.id.is_none() {
        rows.push(Row::new(
            format!(
                "{}: {}",
                l.t("common.playlist_name"),
                name_label(&editor.name)
            ),
            "",
            Action::Smart(SmartAction::EditName),
        ));
    }
    rule_rows(&editor.matches, &[], 0, l, &mut rows);
    sort_rows(state, l, &mut rows);
    limit_rows(state, l, &mut rows);
    let submit = if editor.id.is_some() {
        l.t("common.save")
    } else {
        l.t("common.create")
    };
    rows.push(Row::new(
        format!("✓ {submit}"),
        "",
        Action::Smart(SmartAction::Submit),
    ));
    rows.push(Row::new(
        format!("✕ {}", l.t("common.cancel")),
        "",
        Action::CloseOverlay,
    ));
    OverlayView::list(
        format!(" {title} "),
        format!(
            "[Enter] {}  [Esc] {}",
            l.t("common.apply"),
            l.t("common.cancel")
        ),
        rows,
    )
}

fn name_label(name: &str) -> &str {
    if name.is_empty() { "—" } else { name }
}

fn sort_rows(state: &AppState, l: Locale, rows: &mut Vec<Row>) {
    let editor = &state.smart;
    rows.push(Row::new(
        format!("+ {}", l.t("common.smart_add_sort")),
        "",
        Action::Smart(SmartAction::AddSort),
    ));
    for (index, sort) in editor.sort.iter().enumerate() {
        rows.push(Row::new(
            format!(
                "{} {}: {}",
                l.t("common.smart_sort"),
                index + 1,
                l.t(sort_label_key(sort.by))
            ),
            "",
            Action::Smart(SmartAction::CycleSort(index)),
        ));
        let direction = if sort.desc {
            l.t("common.smart_descending")
        } else {
            l.t("common.smart_ascending")
        };
        rows.push(Row::new(
            format!("  {}: {direction}", l.t("common.smart_sort")),
            "",
            Action::Smart(SmartAction::ToggleSortDesc(index)),
        ));
        rows.push(Row::new(
            format!("  ✕ {}", l.t("common.remove")),
            "",
            Action::Smart(SmartAction::RemoveSort(index)),
        ));
    }
}

fn limit_rows(state: &AppState, l: Locale, rows: &mut Vec<Row>) {
    let editor = &state.smart;
    let limit_label = match editor.limit.kind {
        LimitKind::None => l.t("common.smart_limit_none").to_string(),
        LimitKind::Tracks => l.t("common.smart_limit_tracks").to_string(),
        LimitKind::Duration => l.t("common.smart_limit_duration").to_string(),
    };
    rows.push(Row::new(
        format!("{}: {limit_label}", l.t("common.smart_limit")),
        "",
        Action::Smart(SmartAction::CycleLimit),
    ));
    if editor.limit.kind != LimitKind::None {
        rows.push(Row::new(
            format!(
                "  {}: {}",
                l.t("common.smart_value"),
                name_label(editor.limit_value())
            ),
            "",
            Action::Smart(SmartAction::EditLimit),
        ));
    }
}

fn rule_rows(rule: &RuleEditor, path: &[usize], depth: usize, l: Locale, rows: &mut Vec<Row>) {
    let mut node = rule;
    let mut negated = false;
    while let RuleEditor::Not(inner) = node {
        negated = !negated;
        node = inner;
    }
    match node {
        RuleEditor::Group { any, children } => {
            group_rows(*any, children, path, depth, negated, l, rows);
        }
        RuleEditor::Condition(condition) => {
            condition_rows(condition, path, depth, negated, l, rows);
        }
        RuleEditor::Not(_) => {}
    }
}

fn group_rows(
    any: bool,
    children: &[RuleEditor],
    path: &[usize],
    depth: usize,
    negated: bool,
    l: Locale,
    rows: &mut Vec<Row>,
) {
    let indent = "  ".repeat(depth);
    let match_label = if any {
        l.t("common.smart_match_any")
    } else {
        l.t("common.smart_match_all")
    };
    rows.push(Row::new(
        format!("{indent}◈ {match_label}"),
        "",
        Action::Smart(SmartAction::ToggleAny(path.to_vec())),
    ));
    rows.push(Row::new(
        format!("{indent}  {}: {}", l.t("common.smart_not"), marker(negated)),
        "",
        Action::Smart(SmartAction::ToggleNot(path.to_vec())),
    ));
    if !path.is_empty() {
        rows.push(Row::new(
            format!("{indent}  ✕ {}", l.t("common.remove")),
            "",
            Action::Smart(SmartAction::Remove(path.to_vec())),
        ));
    }
    rows.push(Row::new(
        format!("{indent}  + {}", l.t("common.smart_add_condition")),
        "",
        Action::Smart(SmartAction::AddCondition(path.to_vec())),
    ));
    rows.push(Row::new(
        format!("{indent}  + {}", l.t("common.smart_add_group")),
        "",
        Action::Smart(SmartAction::AddGroup(path.to_vec())),
    ));
    for (index, child) in children.iter().enumerate() {
        let mut child_path = path.to_vec();
        child_path.push(index);
        rule_rows(child, &child_path, depth + 1, l, rows);
    }
}

fn condition_rows(
    condition: &crate::state::smart::ConditionEditor,
    path: &[usize],
    depth: usize,
    negated: bool,
    l: Locale,
    rows: &mut Vec<Row>,
) {
    let indent = "  ".repeat(depth);
    rows.push(Row::new(
        format!(
            "{indent}{}: {}",
            l.t("common.smart_field_label"),
            l.t(condition.field.label_key())
        ),
        "",
        Action::Smart(SmartAction::CycleField(path.to_vec())),
    ));
    rows.push(Row::new(
        format!(
            "{indent}{}: {}",
            l.t("common.smart_op_label"),
            l.t(condition.op.label_key())
        ),
        "",
        Action::Smart(SmartAction::CycleOp(path.to_vec())),
    ));
    if condition.field.kind() != Kind::Flag {
        rows.push(Row::new(
            format!(
                "{indent}{}: {}",
                l.t("common.smart_value"),
                name_label(&condition.value)
            ),
            "",
            Action::Smart(SmartAction::EditConditionValue {
                path: path.to_vec(),
                second: false,
            }),
        ));
    }
    if condition.op == Op::Between {
        rows.push(Row::new(
            format!(
                "{indent}{}: {}",
                l.t("common.smart_to"),
                name_label(&condition.to)
            ),
            "",
            Action::Smart(SmartAction::EditConditionValue {
                path: path.to_vec(),
                second: true,
            }),
        ));
    }
    rows.push(Row::new(
        format!("{indent}{}: {}", l.t("common.smart_not"), marker(negated)),
        "",
        Action::Smart(SmartAction::ToggleNot(path.to_vec())),
    ));
    rows.push(Row::new(
        format!("{indent}✕ {}", l.t("common.remove")),
        "",
        Action::Smart(SmartAction::Remove(path.to_vec())),
    ));
}

fn marker(active: bool) -> &'static str {
    if active { "●" } else { "○" }
}
