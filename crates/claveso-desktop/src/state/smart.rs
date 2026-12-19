use claveso_core::Command;
use claveso_core::protocol::{
    Condition, DateMatch, Id, IdMatch, NumberMatch, Rule, SmartLimit, SmartRules, SortBy, SortKey,
    TextMatch, TextOp,
};
use rune::TextEdit;

use super::{AppState, Detail, Modal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Title,
    Artist,
    Album,
    Genre,
    Format,
    Library,
    Year,
    DurationMs,
    Plays,
    Skips,
    AddedAt,
    LastPlayedAt,
    Favorite,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    Id,
    Date,
    Flag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Is,
    IsNot,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    LessThan,
    GreaterThan,
    Between,
    InLast,
    NotInLast,
    Before,
    After,
}

const TEXT_OPS: &[Op] = &[
    Op::Is,
    Op::IsNot,
    Op::Contains,
    Op::NotContains,
    Op::StartsWith,
    Op::EndsWith,
];
const NUMBER_OPS: &[Op] = &[
    Op::Is,
    Op::IsNot,
    Op::LessThan,
    Op::GreaterThan,
    Op::Between,
];
const ID_OPS: &[Op] = &[Op::Is, Op::IsNot];
const DATE_OPS: &[Op] = &[Op::InLast, Op::NotInLast, Op::Before, Op::After];

impl Field {
    pub(crate) const ALL: [Self; 13] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Genre,
        Self::Format,
        Self::Library,
        Self::Year,
        Self::DurationMs,
        Self::Plays,
        Self::Skips,
        Self::AddedAt,
        Self::LastPlayedAt,
        Self::Favorite,
    ];

    pub(crate) const fn kind(self) -> Kind {
        match self {
            Self::Title | Self::Artist | Self::Album | Self::Genre | Self::Format => Kind::Text,
            Self::Library => Kind::Id,
            Self::Year | Self::DurationMs | Self::Plays | Self::Skips => Kind::Number,
            Self::AddedAt | Self::LastPlayedAt => Kind::Date,
            Self::Favorite => Kind::Flag,
        }
    }

    pub(crate) fn next(self) -> Self {
        let index = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    pub(crate) fn ops(self) -> &'static [Op] {
        match self.kind() {
            Kind::Text => TEXT_OPS,
            Kind::Number => NUMBER_OPS,
            Kind::Id | Kind::Flag => ID_OPS,
            Kind::Date => DATE_OPS,
        }
    }

    pub(crate) fn default_op(self) -> Op {
        self.ops()[0]
    }

    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::Title => "common.smart_field.title",
            Self::Artist => "common.smart_field.artist",
            Self::Album => "common.smart_field.album",
            Self::Genre => "common.smart_field.genre",
            Self::Format => "common.smart_field.format",
            Self::Library => "common.smart_field.library",
            Self::Year => "common.smart_field.year",
            Self::DurationMs => "common.smart_field.duration_ms",
            Self::Plays => "common.smart_field.plays",
            Self::Skips => "common.smart_field.skips",
            Self::AddedAt => "common.smart_field.added_at",
            Self::LastPlayedAt => "common.smart_field.last_played_at",
            Self::Favorite => "common.smart_field.favorite",
        }
    }
}

impl Op {
    pub(crate) fn next(self, ops: &[Op]) -> Self {
        let index = ops.iter().position(|op| *op == self).unwrap_or(0);
        ops[(index + 1) % ops.len()]
    }

    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::Is => "common.smart_op.is",
            Self::IsNot => "common.smart_op.is_not",
            Self::Contains => "common.smart_op.contains",
            Self::NotContains => "common.smart_op.not_contains",
            Self::StartsWith => "common.smart_op.starts_with",
            Self::EndsWith => "common.smart_op.ends_with",
            Self::LessThan => "common.smart_op.less_than",
            Self::GreaterThan => "common.smart_op.greater_than",
            Self::Between => "common.smart_op.between",
            Self::InLast => "common.smart_op.in_last",
            Self::NotInLast => "common.smart_op.not_in_last",
            Self::Before => "common.smart_op.before",
            Self::After => "common.smart_op.after",
        }
    }
}

pub(crate) fn sort_label_key(by: SortBy) -> &'static str {
    match by {
        SortBy::Title => "common.smart_sort_by.title",
        SortBy::Artist => "common.smart_sort_by.artist",
        SortBy::Album => "common.smart_sort_by.album",
        SortBy::Year => "common.smart_sort_by.year",
        SortBy::DurationMs => "common.smart_sort_by.duration_ms",
        SortBy::Plays => "common.smart_sort_by.plays",
        SortBy::AddedAt => "common.smart_sort_by.added_at",
        SortBy::LastPlayedAt => "common.smart_sort_by.last_played_at",
        SortBy::Random => "common.smart_sort_by.random",
    }
}

const SORTS: [SortBy; 9] = [
    SortBy::Title,
    SortBy::Artist,
    SortBy::Album,
    SortBy::Year,
    SortBy::DurationMs,
    SortBy::Plays,
    SortBy::AddedAt,
    SortBy::LastPlayedAt,
    SortBy::Random,
];

pub(crate) struct ConditionEditor {
    pub(crate) field: Field,
    pub(crate) op: Op,
    pub(crate) value: TextEdit,
    pub(crate) to: TextEdit,
    original_date: Option<i64>,
}

impl Default for ConditionEditor {
    fn default() -> Self {
        Self {
            field: Field::Title,
            op: Field::Title.default_op(),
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

pub(crate) struct SortEditor {
    pub(crate) by: SortBy,
    pub(crate) desc: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitKind {
    None,
    Tracks,
    Duration,
}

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
    fn from_rules(id: Option<Id>, rules: &SmartRules) -> Self {
        Self {
            id,
            name: TextEdit::default(),
            matches: {
                let matches = rule_from_protocol(&rules.matches);
                match matches {
                    RuleEditor::Group { .. } => matches,
                    other => RuleEditor::Group {
                        any: false,
                        children: vec![other],
                    },
                }
            },
            sort: rules
                .sort
                .iter()
                .map(|key| SortEditor {
                    by: key.by,
                    desc: key.desc,
                })
                .collect(),
            limit: limit_from_protocol(rules.limit),
            ..Self::default()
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
        self.sort.push(SortEditor {
            by: SortBy::Title,
            desc: false,
        });
    }

    pub(crate) fn cycle_sort(&mut self, index: usize) {
        if let Some(sort) = self.sort.get_mut(index) {
            let at = SORTS.iter().position(|by| *by == sort.by).unwrap_or(0);
            sort.by = SORTS[(at + 1) % SORTS.len()];
        }
    }

    pub(crate) fn toggle_sort_desc(&mut self, index: usize) {
        if let Some(sort) = self.sort.get_mut(index) {
            sort.desc = !sort.desc;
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

    fn build_rules(&self) -> Result<SmartRules, &'static str> {
        let limit = match self.limit.kind {
            LimitKind::None => None,
            LimitKind::Tracks => Some(SmartLimit::Tracks(parse_u32(&self.limit.tracks.text)?)),
            LimitKind::Duration => Some(SmartLimit::DurationMs(parse_i64(
                &self.limit.duration_ms.text,
            )?)),
        };
        Ok(SmartRules {
            matches: build_rule(&self.matches)?,
            sort: self
                .sort
                .iter()
                .map(|sort| SortKey {
                    by: sort.by,
                    desc: sort.desc,
                })
                .collect(),
            limit,
        })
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

const VALUE: &str = "common.smart_invalid_value";
const NUM: &str = "common.smart_invalid_number";

fn parse_i64(text: &str) -> Result<i64, &'static str> {
    text.trim().parse().map_err(|_| NUM)
}

fn build_rule(rule: &RuleEditor) -> Result<Rule, &'static str> {
    match rule {
        RuleEditor::Group { any, children } => {
            let built = children
                .iter()
                .map(build_rule)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(if *any {
                Rule::Any(built)
            } else {
                Rule::All(built)
            })
        }
        RuleEditor::Not(inner) => Ok(Rule::Not(Box::new(build_rule(inner)?))),
        RuleEditor::Condition(condition) => Ok(Rule::Where(build_condition(condition)?)),
    }
}

fn build_condition(condition: &ConditionEditor) -> Result<Condition, &'static str> {
    let field = condition.field;
    let op = condition.op;
    match field.kind() {
        Kind::Text => {
            let value = condition.value.text.trim().to_owned();
            if value.is_empty() {
                return Err(VALUE);
            }
            let op = match op {
                Op::Is => TextOp::Is,
                Op::IsNot => TextOp::IsNot,
                Op::Contains => TextOp::Contains,
                Op::NotContains => TextOp::NotContains,
                Op::StartsWith => TextOp::StartsWith,
                _ => TextOp::EndsWith,
            };
            let matched = TextMatch { op, value };
            Ok(match field {
                Field::Title => Condition::Title(matched),
                Field::Artist => Condition::Artist(matched),
                Field::Album => Condition::Album(matched),
                Field::Genre => Condition::Genre(matched),
                _ => Condition::Format(matched),
            })
        }
        Kind::Number => {
            let value = build_number(condition)?;
            Ok(match field {
                Field::Year => Condition::Year(value),
                Field::DurationMs => Condition::DurationMs(value),
                Field::Plays => Condition::Plays(value),
                _ => Condition::Skips(value),
            })
        }
        Kind::Id => {
            let value: Id = condition.value.text.trim().parse().map_err(|_| VALUE)?;
            let value = match op {
                Op::IsNot => IdMatch::IsNot { value },
                _ => IdMatch::Is { value },
            };
            Ok(Condition::Library(value))
        }
        Kind::Flag => Ok(Condition::Favorite),
        Kind::Date => {
            let value = match op {
                Op::InLast | Op::NotInLast => {
                    let days = parse_u32(&condition.value.text)?;
                    if op == Op::InLast {
                        DateMatch::InLast { days }
                    } else {
                        DateMatch::NotInLast { days }
                    }
                }
                _ => {
                    let text = condition.value.text.trim();
                    let at = condition
                        .original_date
                        .filter(|&original| format_date_ms(original) == text)
                        .map_or_else(|| parse_date_ms(text).ok_or(VALUE), Ok)?;
                    if op == Op::Before {
                        DateMatch::Before { at }
                    } else {
                        DateMatch::After { at }
                    }
                }
            };
            Ok(if field == Field::AddedAt {
                Condition::AddedAt(value)
            } else {
                Condition::LastPlayedAt(value)
            })
        }
    }
}

fn build_number(condition: &ConditionEditor) -> Result<NumberMatch, &'static str> {
    if condition.op == Op::Between {
        let from = parse_i64(&condition.value.text)?;
        let to = parse_i64(&condition.to.text)?;
        if from > to {
            return Err(NUM);
        }
        return Ok(NumberMatch::Between { from, to });
    }
    let value = parse_i64(&condition.value.text)?;
    Ok(match condition.op {
        Op::IsNot => NumberMatch::IsNot { value },
        Op::LessThan => NumberMatch::LessThan { value },
        Op::GreaterThan => NumberMatch::GreaterThan { value },
        _ => NumberMatch::Is { value },
    })
}

fn parse_u32(text: &str) -> Result<u32, &'static str> {
    let value = parse_i64(text)?;
    u32::try_from(value).map_err(|_| NUM)
}

fn rule_from_protocol(rule: &Rule) -> RuleEditor {
    match rule {
        Rule::All(children) => RuleEditor::Group {
            any: false,
            children: children.iter().map(rule_from_protocol).collect(),
        },
        Rule::Any(children) => RuleEditor::Group {
            any: true,
            children: children.iter().map(rule_from_protocol).collect(),
        },
        Rule::Not(inner) => match inner.as_ref() {
            Rule::Not(double) => rule_from_protocol(double),
            other => RuleEditor::Not(Box::new(rule_from_protocol(other))),
        },
        Rule::Where(condition) => {
            RuleEditor::Condition(Box::new(condition_from_protocol(condition)))
        }
    }
}

fn condition_from_protocol(condition: &Condition) -> ConditionEditor {
    let (field, op, value, to) = match condition {
        Condition::Title(matched) => text_from_protocol(Field::Title, matched),
        Condition::Artist(matched) => text_from_protocol(Field::Artist, matched),
        Condition::Album(matched) => text_from_protocol(Field::Album, matched),
        Condition::Genre(matched) => text_from_protocol(Field::Genre, matched),
        Condition::Format(matched) => text_from_protocol(Field::Format, matched),
        Condition::Library(matched) => match matched {
            IdMatch::Is { value } => (Field::Library, Op::Is, value.to_string(), String::new()),
            IdMatch::IsNot { value } => {
                (Field::Library, Op::IsNot, value.to_string(), String::new())
            }
        },
        Condition::Year(number) => number_from_protocol(Field::Year, number),
        Condition::DurationMs(number) => number_from_protocol(Field::DurationMs, number),
        Condition::Plays(number) => number_from_protocol(Field::Plays, number),
        Condition::Skips(number) => number_from_protocol(Field::Skips, number),
        Condition::AddedAt(date) => date_from_protocol(Field::AddedAt, date),
        Condition::LastPlayedAt(date) => date_from_protocol(Field::LastPlayedAt, date),
        Condition::Favorite => (Field::Favorite, Op::Is, String::new(), String::new()),
    };
    let original_date = match condition {
        Condition::AddedAt(DateMatch::Before { at } | DateMatch::After { at })
        | Condition::LastPlayedAt(DateMatch::Before { at } | DateMatch::After { at }) => Some(*at),
        _ => None,
    };
    ConditionEditor {
        field,
        op,
        value: TextEdit::new(&value),
        to: TextEdit::new(&to),
        original_date,
    }
}

fn text_from_protocol(field: Field, matched: &TextMatch) -> (Field, Op, String, String) {
    let op = match matched.op {
        TextOp::Is => Op::Is,
        TextOp::IsNot => Op::IsNot,
        TextOp::Contains => Op::Contains,
        TextOp::NotContains => Op::NotContains,
        TextOp::StartsWith => Op::StartsWith,
        TextOp::EndsWith => Op::EndsWith,
    };
    (field, op, matched.value.clone(), String::new())
}

fn number_from_protocol(field: Field, number: &NumberMatch) -> (Field, Op, String, String) {
    match number {
        NumberMatch::Is { value } => (field, Op::Is, value.to_string(), String::new()),
        NumberMatch::IsNot { value } => (field, Op::IsNot, value.to_string(), String::new()),
        NumberMatch::LessThan { value } => (field, Op::LessThan, value.to_string(), String::new()),
        NumberMatch::GreaterThan { value } => {
            (field, Op::GreaterThan, value.to_string(), String::new())
        }
        NumberMatch::Between { from, to } => (field, Op::Between, from.to_string(), to.to_string()),
    }
}

fn date_from_protocol(field: Field, date: &DateMatch) -> (Field, Op, String, String) {
    match date {
        DateMatch::InLast { days } => (field, Op::InLast, days.to_string(), String::new()),
        DateMatch::NotInLast { days } => (field, Op::NotInLast, days.to_string(), String::new()),
        DateMatch::Before { at } => (field, Op::Before, format_date_ms(*at), String::new()),
        DateMatch::After { at } => (field, Op::After, format_date_ms(*at), String::new()),
    }
}

fn limit_from_protocol(limit: Option<SmartLimit>) -> LimitEditor {
    let mut out = LimitEditor::default();
    match limit {
        None => out.kind = LimitKind::None,
        Some(SmartLimit::Tracks(count)) => {
            out.kind = LimitKind::Tracks;
            out.tracks = TextEdit::new(count.to_string());
        }
        Some(SmartLimit::DurationMs(ms)) => {
            out.kind = LimitKind::Duration;
            out.duration_ms = TextEdit::new(ms.to_string());
        }
    }
    out
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let shifted = i64::from(month) + if month > 2 { -3 } else { 9 };
    let doy = (153 * shifted + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    (
        year + i64::from(month <= 2),
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

pub(crate) fn parse_date_ms(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if !(1..=9999).contains(&year)
        || parts.next().is_some()
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if civil_from_days(days) != (year, month, day) {
        return None;
    }
    Some(days * 86_400_000)
}

pub(crate) fn format_date_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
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
        DateMatch, IdMatch, Rule, SmartLimit, SmartRules, SortBy, SortKey, TextMatch, TextOp,
    };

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
