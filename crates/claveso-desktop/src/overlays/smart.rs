use rune::{El, ScrollSpec, col, el, row, text};

use crate::icons;
use crate::state::AppState;
use crate::state::smart::{
    ConditionEditor, Field, Kind, LimitKind, Op, RuleEditor, sort_label_key,
};
use crate::theme::{TYPE_CAPTION, space};
use crate::widgets::{
    chip, icon_button, modal_frame, primary_button, secondary_button, text_field,
};

const SMART_MODAL_W: f32 = 560.0;
const SMART_BODY_MAX_H: f32 = 380.0;

pub(super) fn view(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let editor = &state.smart;
    let title = if editor.id.is_some() {
        l.t("common.smart_edit")
    } else {
        l.t("common.smart_new")
    };
    let mut body = col().w_full().gap(space::MD);
    if editor.id.is_none() {
        body = body.child(type_selector(state, true)).child(
            text_field(
                &editor.name,
                "smart-name",
                l.t("common.playlist_name"),
                l.t("common.playlist_name_placeholder"),
                p,
            )
            .on_edit(|s: &mut AppState| &mut s.smart.name)
            .on_submit(|s: &mut AppState, _| s.submit_smart()),
        );
    }
    body = body
        .child(rule_view(state, &editor.matches, &[], true))
        .child(sort_section(state))
        .child(limit_section(state));
    let submit_label = if editor.id.is_some() {
        l.t("common.save")
    } else {
        l.t("common.create")
    };
    let mut modal = modal_frame("smart-modal", title, p).w(SMART_MODAL_W).child(
        el().w_full()
            .max_h(SMART_BODY_MAX_H)
            .scroll(ScrollSpec::default())
            .child(body),
    );
    if let Some(error) = &state.smart_error {
        modal = modal.child(text(error.clone()).font(TYPE_CAPTION).color(p.warn).wrap());
    }
    modal.child(
        row()
            .w_full()
            .justify_between()
            .child(secondary_button(
                "smart-cancel",
                l.t("common.cancel"),
                None,
                p,
                |s: &mut AppState| s.modal = None,
            ))
            .child(primary_button(
                "smart-submit",
                submit_label,
                None,
                p,
                AppState::submit_smart,
            )),
    )
}

pub(super) fn type_selector(state: &AppState, smart: bool) -> El {
    let p = state.palette();
    let l = state.locale();
    row()
        .w_full()
        .gap(space::SM)
        .child(chip(
            "playlist-type-plain",
            l.t("common.playlist_plain"),
            !smart,
            p,
            |s: &mut AppState| s.switch_playlist_type(false),
        ))
        .child(chip(
            "playlist-type-smart",
            l.t("common.smart_playlist"),
            smart,
            p,
            |s: &mut AppState| s.switch_playlist_type(true),
        ))
}

fn path_key(path: &[usize]) -> String {
    if path.is_empty() {
        return "root".to_owned();
    }
    path.iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

fn split_not(mut rule: &RuleEditor) -> (&RuleEditor, bool) {
    let mut negated = false;
    while let RuleEditor::Not(inner) = rule {
        negated = !negated;
        rule = inner;
    }
    (rule, negated)
}

fn rule_view(state: &AppState, rule: &RuleEditor, path: &[usize], root: bool) -> El {
    let (inner, negated) = split_not(rule);
    let key = path_key(path);
    match inner {
        RuleEditor::Group { any, children } => {
            group_view(state, *any, children, path, root, negated, &key)
        }
        RuleEditor::Condition(condition) => {
            condition_view(state, condition, path, root, negated, &key)
        }
        RuleEditor::Not(_) => el(),
    }
}

fn group_view(
    state: &AppState,
    any: bool,
    children: &[RuleEditor],
    path: &[usize],
    root: bool,
    negated: bool,
    key: &str,
) -> El {
    let p = state.palette();
    let l = state.locale();
    let path = path.to_vec();
    let match_label = if any {
        l.t("common.smart_match_any")
    } else {
        l.t("common.smart_match_all")
    };
    let toggle_path = path.clone();
    let not_path = path.clone();
    let remove_path = path.clone();
    let add_path = path.clone();
    let group_path = path.clone();
    let mut header = row()
        .shrink_by(0.0)
        .w_full()
        .gap(space::SM)
        .center_y()
        .flex_wrap()
        .child(chip(
            format!("smart-match-{key}"),
            match_label,
            any,
            p,
            move |s: &mut AppState| s.smart.toggle_any(&toggle_path),
        ))
        .child(chip(
            format!("smart-not-{key}"),
            l.t("common.smart_not"),
            negated,
            p,
            move |s: &mut AppState| s.smart.toggle_not(&not_path),
        ));
    if !root {
        header = header.child(chip(
            format!("smart-remove-{key}"),
            l.t("common.remove"),
            false,
            p,
            move |s: &mut AppState| s.smart.remove(&remove_path),
        ));
    }
    header = header
        .child(chip(
            format!("smart-add-condition-{key}"),
            l.t("common.smart_add_condition"),
            false,
            p,
            move |s: &mut AppState| s.smart.add_condition(&add_path),
        ))
        .child(chip(
            format!("smart-add-group-{key}"),
            l.t("common.smart_add_group"),
            false,
            p,
            move |s: &mut AppState| s.smart.add_group(&group_path),
        ));
    children.iter().enumerate().fold(
        col()
            .key(format!("smart-group-{key}"))
            .shrink_by(0.0)
            .w_full()
            .gap(space::SM)
            .padding(space::MD)
            .radius(crate::theme::RADIUS)
            .fill(p.well)
            .child(header),
        |acc, (index, child)| {
            let mut child_path = path.clone();
            child_path.push(index);
            acc.child(rule_view(state, child, &child_path, false))
        },
    )
}

fn condition_view(
    state: &AppState,
    condition: &ConditionEditor,
    path: &[usize],
    root: bool,
    negated: bool,
    key: &str,
) -> El {
    let p = state.palette();
    let l = state.locale();
    let path = path.to_vec();
    let field_path = path.clone();
    let op_path = path.clone();
    let value_path = path.clone();
    let to_path = path.clone();
    let not_path = path.clone();
    let remove_path = path;
    let between = condition.op == Op::Between;
    let has_value = condition.field.kind() != Kind::Flag;
    let mut fields = row()
        .shrink_by(0.0)
        .w_full()
        .gap(space::SM)
        .center_y()
        .flex_wrap()
        .child(chip(
            format!("smart-field-{key}"),
            l.t(condition.field.label_key()),
            false,
            p,
            move |s: &mut AppState| s.smart.cycle_field(&field_path),
        ));
    if has_value {
        fields = fields.child(chip(
            format!("smart-op-{key}"),
            l.t(condition.op.label_key()),
            false,
            p,
            move |s: &mut AppState| s.smart.cycle_op(&op_path),
        ));
        fields = fields.child(
            text_field(
                &condition.value,
                format!("smart-value-{key}"),
                value_label(l, condition.op),
                value_placeholder(condition.field, condition.op),
                p,
            )
            .grow(1.0)
            .on_edit(move |s: &mut AppState| s.smart.value_mut(&value_path, false)),
        );
    }
    if has_value && between {
        fields = fields.child(
            text_field(
                &condition.to,
                format!("smart-to-{key}"),
                l.t("common.smart_to"),
                "",
                p,
            )
            .grow(1.0)
            .on_edit(move |s: &mut AppState| s.smart.value_mut(&to_path, true)),
        );
    }
    fields = fields.child(chip(
        format!("smart-not-{key}"),
        l.t("common.smart_not"),
        negated,
        p,
        move |s: &mut AppState| s.smart.toggle_not(&not_path),
    ));
    if !root {
        fields = fields.child(icon_button(
            format!("smart-remove-{key}"),
            l.t("common.remove"),
            &icons::TRASH,
            p,
            move |s: &mut AppState| s.smart.remove(&remove_path),
        ));
    }
    fields
}

fn value_label(l: claveso_core::i18n::Locale, op: Op) -> claveso_core::i18n::Text {
    if matches!(op, Op::InLast | Op::NotInLast) {
        return l.t("common.smart_days");
    }
    if matches!(op, Op::Before | Op::After) {
        return l.t("common.smart_date");
    }
    l.t("common.smart_value")
}

fn value_placeholder(field: Field, op: Op) -> &'static str {
    if matches!(op, Op::Before | Op::After) {
        return "YYYY-MM-DD";
    }
    match field.kind() {
        Kind::Date => "90",
        Kind::Id => "7",
        Kind::Number if field == Field::Year => "1970",
        Kind::Number => "0",
        Kind::Flag | Kind::Text => "Jazz",
    }
}

fn sort_section(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let mut section = col().shrink_by(0.0).w_full().gap(space::SM).child(
        text(l.t("common.smart_sort").to_string())
            .font(TYPE_CAPTION)
            .color(p.soft),
    );
    for (index, sort) in state.smart.sort.iter().enumerate() {
        let cycle = index;
        let toggle = index;
        let remove = index;
        section = section.child(
            row()
                .shrink_by(0.0)
                .w_full()
                .gap(space::SM)
                .center_y()
                .child(chip(
                    format!("smart-sort-by-{index}"),
                    l.t(sort_label_key(sort.by)),
                    false,
                    p,
                    move |s: &mut AppState| s.smart.cycle_sort(cycle),
                ))
                .child(chip(
                    format!("smart-sort-desc-{index}"),
                    if sort.desc {
                        l.t("common.smart_descending")
                    } else {
                        l.t("common.smart_ascending")
                    },
                    sort.desc,
                    p,
                    move |s: &mut AppState| s.smart.toggle_sort_desc(toggle),
                ))
                .child(icon_button(
                    format!("smart-sort-remove-{index}"),
                    l.t("common.remove"),
                    &icons::CLOSE,
                    p,
                    move |s: &mut AppState| s.smart.remove_sort(remove),
                )),
        );
    }
    section.child(
        chip(
            "smart-add-sort",
            l.t("common.smart_add_sort"),
            false,
            p,
            |s: &mut AppState| s.smart.add_sort(),
        )
        .shrink_by(0.0),
    )
}

fn limit_section(state: &AppState) -> El {
    let p = state.palette();
    let l = state.locale();
    let editor = &state.smart;
    let label = match editor.limit.kind {
        LimitKind::None => l.t("common.smart_limit_none"),
        LimitKind::Tracks => l.t("common.smart_limit_tracks"),
        LimitKind::Duration => l.t("common.smart_limit_duration"),
    };
    let mut section = col()
        .shrink_by(0.0)
        .w_full()
        .gap(space::SM)
        .child(
            text(l.t("common.smart_limit").to_string())
                .font(TYPE_CAPTION)
                .color(p.soft),
        )
        .child(
            row()
                .shrink_by(0.0)
                .w_full()
                .gap(space::SM)
                .center_y()
                .child(chip(
                    "smart-limit-kind",
                    label,
                    editor.limit.kind != LimitKind::None,
                    p,
                    |s: &mut AppState| s.smart.cycle_limit(),
                )),
        );
    if editor.limit.kind != LimitKind::None {
        let field_label = match editor.limit.kind {
            LimitKind::Tracks => l.t("common.smart_limit_tracks"),
            LimitKind::Duration => l.t("common.smart_limit_duration"),
            LimitKind::None => l.t("common.smart_value"),
        };
        section = section.child(
            text_field(
                editor.limit_value(),
                "smart-limit-value",
                field_label,
                if editor.limit.kind == LimitKind::Tracks {
                    "100"
                } else {
                    "3600000"
                },
                p,
            )
            .on_edit(|s: &mut AppState| s.smart.limit_value_mut()),
        );
    }
    section
}
