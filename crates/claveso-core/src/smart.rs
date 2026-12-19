//! Shared Smart Playlist rule draft model and protocol conversion.

use claveso_sdk::protocol::{
    Condition, DateMatch, Id, IdMatch, NumberMatch, Rule, SmartLimit, SmartRules, SortBy, SortKey,
    TextMatch, TextOp,
};

/// Track field addressed by a Smart Playlist condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartField {
    /// Track title.
    Title,
    /// Track artist.
    Artist,
    /// Release album.
    Album,
    /// Track genre.
    Genre,
    /// Audio format.
    Format,
    /// Library identifier.
    Library,
    /// Release year.
    Year,
    /// Track duration in milliseconds.
    DurationMs,
    /// Play count.
    Plays,
    /// Skip count.
    Skips,
    /// Date added to the library.
    AddedAt,
    /// Date last played.
    LastPlayedAt,
    /// Favorite flag.
    Favorite,
}

/// Value type editing a [`SmartField`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartFieldKind {
    /// Free text.
    Text,
    /// Whole number.
    Number,
    /// Identifier.
    Id,
    /// Calendar date or rolling days.
    Date,
    /// Yes/no flag.
    Flag,
}

/// Comparison operator for a Smart Playlist condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartOp {
    /// Equals.
    Is,
    /// Does not equal.
    IsNot,
    /// Contains text.
    Contains,
    /// Does not contain text.
    NotContains,
    /// Starts with text.
    StartsWith,
    /// Ends with text.
    EndsWith,
    /// Less than.
    LessThan,
    /// Greater than.
    GreaterThan,
    /// Inclusive range.
    Between,
    /// Within the last number of days.
    InLast,
    /// Outside the last number of days.
    NotInLast,
    /// Before a date.
    Before,
    /// After a date.
    After,
}

const TEXT_OPS: &[SmartOp] = &[
    SmartOp::Is,
    SmartOp::IsNot,
    SmartOp::Contains,
    SmartOp::NotContains,
    SmartOp::StartsWith,
    SmartOp::EndsWith,
];
const NUMBER_OPS: &[SmartOp] = &[
    SmartOp::Is,
    SmartOp::IsNot,
    SmartOp::LessThan,
    SmartOp::GreaterThan,
    SmartOp::Between,
];
const ID_OPS: &[SmartOp] = &[SmartOp::Is, SmartOp::IsNot];
const DATE_OPS: &[SmartOp] = &[
    SmartOp::InLast,
    SmartOp::NotInLast,
    SmartOp::Before,
    SmartOp::After,
];

impl SmartField {
    /// Every field in cycle order.
    pub const ALL: [Self; 13] = [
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

    /// Value kind edited for this field.
    #[must_use]
    pub const fn kind(self) -> SmartFieldKind {
        match self {
            Self::Title | Self::Artist | Self::Album | Self::Genre | Self::Format => {
                SmartFieldKind::Text
            }
            Self::Library => SmartFieldKind::Id,
            Self::Year | Self::DurationMs | Self::Plays | Self::Skips => SmartFieldKind::Number,
            Self::AddedAt | Self::LastPlayedAt => SmartFieldKind::Date,
            Self::Favorite => SmartFieldKind::Flag,
        }
    }

    /// Next field in [`Self::ALL`].
    #[must_use]
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|field| *field == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// Operators allowed for this field.
    #[must_use]
    pub const fn ops(self) -> &'static [SmartOp] {
        match self.kind() {
            SmartFieldKind::Text => TEXT_OPS,
            SmartFieldKind::Number => NUMBER_OPS,
            SmartFieldKind::Id | SmartFieldKind::Flag => ID_OPS,
            SmartFieldKind::Date => DATE_OPS,
        }
    }

    /// First operator for a newly selected field.
    #[must_use]
    pub const fn default_op(self) -> SmartOp {
        self.ops()[0]
    }

    /// Translation key for the field label.
    #[must_use]
    pub const fn label_key(self) -> &'static str {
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

impl SmartOp {
    /// Next operator inside `ops`.
    #[must_use]
    pub fn next(self, ops: &[Self]) -> Self {
        let index = ops.iter().position(|op| *op == self).unwrap_or(0);
        ops[(index + 1) % ops.len()]
    }

    /// Translation key for the operator label.
    #[must_use]
    pub const fn label_key(self) -> &'static str {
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

/// Translation key for a sort key.
#[must_use]
pub const fn sort_label_key(by: SortBy) -> &'static str {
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

const SORT_CYCLE: [SortBy; 9] = [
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

/// Next sort key in the UI cycle.
#[must_use]
pub fn next_sort(by: SortBy) -> SortBy {
    let index = SORT_CYCLE.iter().position(|item| *item == by).unwrap_or(0);
    SORT_CYCLE[(index + 1) % SORT_CYCLE.len()]
}

/// Parses `YYYY-MM-DD` as UTC midnight Unix milliseconds.
#[must_use]
pub fn parse_date_ms(text: &str) -> Option<i64> {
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

/// Formats UTC midnight Unix milliseconds as `YYYY-MM-DD`.
#[must_use]
pub fn format_date_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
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

/// Editable text draft of one Smart Playlist condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartConditionDraft {
    /// Selected field.
    pub field: SmartField,
    /// Selected operator.
    pub op: SmartOp,
    /// Main value text.
    pub value: String,
    /// Upper bound text for `Between`.
    pub to: String,
    /// Original Unix timestamp kept for untouched date values.
    pub original_date: Option<i64>,
}

impl Default for SmartConditionDraft {
    fn default() -> Self {
        let field = SmartField::Title;
        Self {
            field,
            op: field.default_op(),
            value: String::new(),
            to: String::new(),
            original_date: None,
        }
    }
}

impl SmartConditionDraft {
    /// Loads a protocol condition into editable text.
    #[must_use]
    pub fn from_protocol(condition: &Condition) -> Self {
        let (field, op, value, to) = match condition {
            Condition::Title(matched) => text_from_protocol(SmartField::Title, matched),
            Condition::Artist(matched) => text_from_protocol(SmartField::Artist, matched),
            Condition::Album(matched) => text_from_protocol(SmartField::Album, matched),
            Condition::Genre(matched) => text_from_protocol(SmartField::Genre, matched),
            Condition::Format(matched) => text_from_protocol(SmartField::Format, matched),
            Condition::Library(matched) => match matched {
                IdMatch::Is { value } => (
                    SmartField::Library,
                    SmartOp::Is,
                    value.to_string(),
                    String::new(),
                ),
                IdMatch::IsNot { value } => (
                    SmartField::Library,
                    SmartOp::IsNot,
                    value.to_string(),
                    String::new(),
                ),
            },
            Condition::Year(number) => number_from_protocol(SmartField::Year, number),
            Condition::DurationMs(number) => number_from_protocol(SmartField::DurationMs, number),
            Condition::Plays(number) => number_from_protocol(SmartField::Plays, number),
            Condition::Skips(number) => number_from_protocol(SmartField::Skips, number),
            Condition::AddedAt(date) => date_from_protocol(SmartField::AddedAt, date),
            Condition::LastPlayedAt(date) => date_from_protocol(SmartField::LastPlayedAt, date),
            Condition::Favorite => (
                SmartField::Favorite,
                SmartOp::Is,
                String::new(),
                String::new(),
            ),
        };
        let original_date = match condition {
            Condition::AddedAt(DateMatch::Before { at } | DateMatch::After { at })
            | Condition::LastPlayedAt(DateMatch::Before { at } | DateMatch::After { at }) => {
                Some(*at)
            }
            _ => None,
        };
        Self {
            field,
            op,
            value,
            to,
            original_date,
        }
    }

    /// Builds the protocol condition or returns a validation message key.
    ///
    /// # Errors
    ///
    /// Returns the translation key of the invalid field when the text cannot be parsed.
    pub fn to_protocol(&self) -> Result<Condition, &'static str> {
        let field = self.field;
        let op = self.op;
        match field.kind() {
            SmartFieldKind::Text => {
                let value = self.value.trim().to_owned();
                if value.is_empty() {
                    return Err(VALUE);
                }
                let op = match op {
                    SmartOp::Is => TextOp::Is,
                    SmartOp::IsNot => TextOp::IsNot,
                    SmartOp::Contains => TextOp::Contains,
                    SmartOp::NotContains => TextOp::NotContains,
                    SmartOp::StartsWith => TextOp::StartsWith,
                    _ => TextOp::EndsWith,
                };
                let matched = TextMatch { op, value };
                Ok(match field {
                    SmartField::Title => Condition::Title(matched),
                    SmartField::Artist => Condition::Artist(matched),
                    SmartField::Album => Condition::Album(matched),
                    SmartField::Genre => Condition::Genre(matched),
                    _ => Condition::Format(matched),
                })
            }
            SmartFieldKind::Number => {
                let value = build_number(self)?;
                Ok(match field {
                    SmartField::Year => Condition::Year(value),
                    SmartField::DurationMs => Condition::DurationMs(value),
                    SmartField::Plays => Condition::Plays(value),
                    _ => Condition::Skips(value),
                })
            }
            SmartFieldKind::Id => {
                let value: Id = self.value.trim().parse().map_err(|_| VALUE)?;
                let value = match op {
                    SmartOp::IsNot => IdMatch::IsNot { value },
                    _ => IdMatch::Is { value },
                };
                Ok(Condition::Library(value))
            }
            SmartFieldKind::Flag => Ok(Condition::Favorite),
            SmartFieldKind::Date => {
                let value = match op {
                    SmartOp::InLast | SmartOp::NotInLast => {
                        let days = parse_u32(&self.value)?;
                        if op == SmartOp::InLast {
                            DateMatch::InLast { days }
                        } else {
                            DateMatch::NotInLast { days }
                        }
                    }
                    _ => {
                        let text = self.value.trim();
                        let at = self
                            .original_date
                            .filter(|&original| format_date_ms(original) == text)
                            .map_or_else(|| parse_date_ms(text).ok_or(VALUE), Ok)?;
                        if op == SmartOp::Before {
                            DateMatch::Before { at }
                        } else {
                            DateMatch::After { at }
                        }
                    }
                };
                Ok(if field == SmartField::AddedAt {
                    Condition::AddedAt(value)
                } else {
                    Condition::LastPlayedAt(value)
                })
            }
        }
    }
}

fn build_number(condition: &SmartConditionDraft) -> Result<NumberMatch, &'static str> {
    if condition.op == SmartOp::Between {
        let from = parse_i64(&condition.value)?;
        let to = parse_i64(&condition.to)?;
        if from > to {
            return Err(NUM);
        }
        return Ok(NumberMatch::Between { from, to });
    }
    let value = parse_i64(&condition.value)?;
    Ok(match condition.op {
        SmartOp::IsNot => NumberMatch::IsNot { value },
        SmartOp::LessThan => NumberMatch::LessThan { value },
        SmartOp::GreaterThan => NumberMatch::GreaterThan { value },
        _ => NumberMatch::Is { value },
    })
}

/// Editable rule tree draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmartRuleDraft {
    /// All (`any == false`) or any (`any == true`) children.
    Group {
        /// Whether any child may match instead of all.
        any: bool,
        /// Child rules.
        children: Vec<Self>,
    },
    /// Negated child rule.
    Not(Box<Self>),
    /// Leaf condition.
    Condition(Box<SmartConditionDraft>),
}

impl Default for SmartRuleDraft {
    fn default() -> Self {
        Self::Condition(Box::default())
    }
}

impl SmartRuleDraft {
    /// Loads a protocol rule tree into editable drafts.
    #[must_use]
    pub fn from_protocol(rule: &Rule) -> Self {
        match rule {
            Rule::All(children) => Self::Group {
                any: false,
                children: children.iter().map(Self::from_protocol).collect(),
            },
            Rule::Any(children) => Self::Group {
                any: true,
                children: children.iter().map(Self::from_protocol).collect(),
            },
            Rule::Not(inner) => match inner.as_ref() {
                Rule::Not(double) => Self::from_protocol(double),
                other => Self::Not(Box::new(Self::from_protocol(other))),
            },
            Rule::Where(condition) => {
                Self::Condition(Box::new(SmartConditionDraft::from_protocol(condition)))
            }
        }
    }

    /// Builds the protocol rule tree or returns a validation message key.
    ///
    /// # Errors
    ///
    /// Returns the translation key of an invalid condition.
    pub fn to_protocol(&self) -> Result<Rule, &'static str> {
        match self {
            Self::Group { any, children } => {
                let built = children
                    .iter()
                    .map(Self::to_protocol)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(if *any {
                    Rule::Any(built)
                } else {
                    Rule::All(built)
                })
            }
            Self::Not(inner) => Ok(Rule::Not(Box::new(inner.to_protocol()?))),
            Self::Condition(condition) => Ok(Rule::Where(condition.to_protocol()?)),
        }
    }
}

/// Smart Playlist limit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartLimitKind {
    /// No limit.
    None,
    /// Maximum number of tracks.
    Tracks,
    /// Maximum total duration in milliseconds.
    Duration,
}

/// Editable Smart Playlist limit draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartLimitDraft {
    /// Selected limit mode.
    pub kind: SmartLimitKind,
    /// Track count text.
    pub tracks: String,
    /// Duration text in milliseconds.
    pub duration_ms: String,
}

impl Default for SmartLimitDraft {
    fn default() -> Self {
        Self {
            kind: SmartLimitKind::None,
            tracks: String::new(),
            duration_ms: String::new(),
        }
    }
}

impl SmartLimitDraft {
    /// Loads a protocol limit into an editable draft.
    #[must_use]
    pub fn from_protocol(limit: Option<SmartLimit>) -> Self {
        let mut out = Self::default();
        match limit {
            None => out.kind = SmartLimitKind::None,
            Some(SmartLimit::Tracks(count)) => {
                out.kind = SmartLimitKind::Tracks;
                out.tracks = count.to_string();
            }
            Some(SmartLimit::DurationMs(ms)) => {
                out.kind = SmartLimitKind::Duration;
                out.duration_ms = ms.to_string();
            }
        }
        out
    }

    /// Builds the protocol limit or returns a validation message key.
    ///
    /// # Errors
    ///
    /// Returns the translation key when the limit number is invalid.
    pub fn to_protocol(&self) -> Result<Option<SmartLimit>, &'static str> {
        match self.kind {
            SmartLimitKind::None => Ok(None),
            SmartLimitKind::Tracks => Ok(Some(SmartLimit::Tracks(parse_u32(&self.tracks)?))),
            SmartLimitKind::Duration => {
                Ok(Some(SmartLimit::DurationMs(parse_i64(&self.duration_ms)?)))
            }
        }
    }

    /// Text for the active limit mode.
    #[must_use]
    pub fn value(&self) -> &str {
        match self.kind {
            SmartLimitKind::None | SmartLimitKind::Tracks => &self.tracks,
            SmartLimitKind::Duration => &self.duration_ms,
        }
    }

    /// Mutable text for the active limit mode.
    pub fn value_mut(&mut self) -> &mut String {
        match self.kind {
            SmartLimitKind::None | SmartLimitKind::Tracks => &mut self.tracks,
            SmartLimitKind::Duration => &mut self.duration_ms,
        }
    }

    /// Cycles through no limit, track limit, and duration limit.
    pub fn cycle(&mut self) {
        self.kind = match self.kind {
            SmartLimitKind::None => SmartLimitKind::Tracks,
            SmartLimitKind::Tracks => SmartLimitKind::Duration,
            SmartLimitKind::Duration => SmartLimitKind::None,
        };
    }
}

/// Editable sort key draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartSortDraft {
    /// Sort key.
    pub by: SortBy,
    /// Whether the order is descending.
    pub desc: bool,
}

impl SmartSortDraft {
    /// Cycles to the next sort key.
    pub fn cycle(&mut self) {
        self.by = next_sort(self.by);
    }

    /// Toggles ascending/descending order.
    pub fn toggle_desc(&mut self) {
        self.desc = !self.desc;
    }
}

/// Complete editable Smart Playlist rules draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartRulesDraft {
    /// Match tree.
    pub matches: SmartRuleDraft,
    /// Sort keys.
    pub sort: Vec<SmartSortDraft>,
    /// Limit settings.
    pub limit: SmartLimitDraft,
}

impl Default for SmartRulesDraft {
    fn default() -> Self {
        Self {
            matches: SmartRuleDraft::Group {
                any: false,
                children: vec![SmartRuleDraft::default()],
            },
            sort: Vec::new(),
            limit: SmartLimitDraft::default(),
        }
    }
}

impl SmartRulesDraft {
    /// Loads protocol rules into a draft, wrapping a bare root condition in an `All` group.
    #[must_use]
    pub fn from_protocol(rules: &SmartRules) -> Self {
        let matches = SmartRuleDraft::from_protocol(&rules.matches);
        let matches = match matches {
            SmartRuleDraft::Group { .. } => matches,
            other => SmartRuleDraft::Group {
                any: false,
                children: vec![other],
            },
        };
        Self {
            matches,
            sort: rules
                .sort
                .iter()
                .map(|key| SmartSortDraft {
                    by: key.by,
                    desc: key.desc,
                })
                .collect(),
            limit: SmartLimitDraft::from_protocol(rules.limit),
        }
    }

    /// Builds protocol rules or returns a validation message key.
    ///
    /// # Errors
    ///
    /// Returns the translation key of an invalid condition or limit.
    pub fn to_protocol(&self) -> Result<SmartRules, &'static str> {
        Ok(SmartRules {
            matches: self.matches.to_protocol()?,
            sort: self
                .sort
                .iter()
                .map(|sort| SortKey {
                    by: sort.by,
                    desc: sort.desc,
                })
                .collect(),
            limit: self.limit.to_protocol()?,
        })
    }
}

/// Mutable tree editor for a Smart Playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartEditor {
    /// Existing playlist id, or `None` for a new playlist.
    pub id: Option<Id>,
    /// Playlist name.
    pub name: String,
    /// Match tree.
    pub matches: SmartRuleDraft,
    /// Sort keys.
    pub sort: Vec<SmartSortDraft>,
    /// Limit settings.
    pub limit: SmartLimitDraft,
    fallback: String,
}

impl Default for SmartEditor {
    fn default() -> Self {
        let draft = SmartRulesDraft::default();
        Self {
            id: None,
            name: String::new(),
            matches: draft.matches,
            sort: draft.sort,
            limit: draft.limit,
            fallback: String::new(),
        }
    }
}

impl SmartEditor {
    /// Builds an editor for `rules`.
    #[must_use]
    pub fn from_rules(id: Option<Id>, rules: &SmartRules) -> Self {
        let draft = SmartRulesDraft::from_protocol(rules);
        Self {
            id,
            name: String::new(),
            matches: draft.matches,
            sort: draft.sort,
            limit: draft.limit,
            fallback: String::new(),
        }
    }

    /// Builds protocol rules or returns a validation message key.
    ///
    /// # Errors
    ///
    /// Returns the translation key of an invalid condition or limit.
    pub fn build_rules(&self) -> Result<SmartRules, &'static str> {
        SmartRulesDraft {
            matches: self.matches.clone(),
            sort: self.sort.clone(),
            limit: self.limit.clone(),
        }
        .to_protocol()
    }

    /// Mutable condition at `path`.
    pub fn condition_mut(&mut self, path: &[usize]) -> Option<&mut SmartConditionDraft> {
        find_condition(&mut self.matches, path)
    }

    /// Mutable value text at `path`.
    pub fn value_mut(&mut self, path: &[usize], second: bool) -> &mut String {
        if let Some(condition) = find_condition(&mut self.matches, path) {
            return if second {
                &mut condition.to
            } else {
                &mut condition.value
            };
        }
        &mut self.fallback
    }

    /// Condition value text at `path`, if the node is a condition.
    #[must_use]
    pub fn condition_value(&self, path: &[usize], second: bool) -> Option<String> {
        let mut node = &self.matches;
        for &index in path {
            let SmartRuleDraft::Group { children, .. } = inner_ref(node) else {
                return None;
            };
            node = children.get(index)?;
        }
        match inner_ref(node) {
            SmartRuleDraft::Condition(condition) => Some(if second {
                condition.to.clone()
            } else {
                condition.value.clone()
            }),
            _ => None,
        }
    }

    /// Text for the active limit mode.
    #[must_use]
    pub fn limit_value(&self) -> &str {
        self.limit.value()
    }

    /// Mutable text for the active limit mode.
    pub fn limit_value_mut(&mut self) -> &mut String {
        self.limit.value_mut()
    }

    /// Adds an empty condition to the group at `path`.
    pub fn add_condition(&mut self, path: &[usize]) {
        if let Some(children) = self.group_mut(path) {
            children.push(SmartRuleDraft::default());
        }
    }

    /// Adds an empty group to the group at `path`.
    pub fn add_group(&mut self, path: &[usize]) {
        if let Some(children) = self.group_mut(path) {
            children.push(SmartRuleDraft::Group {
                any: false,
                children: Vec::new(),
            });
        }
    }

    /// Removes the node at `path`.
    pub fn remove(&mut self, path: &[usize]) {
        let Some((&last, parent)) = path.split_last() else {
            return;
        };
        if let Some(children) = self.group_mut(parent)
            && last < children.len()
        {
            children.remove(last);
        }
    }

    /// Toggles all/any on the group at `path`.
    pub fn toggle_any(&mut self, path: &[usize]) {
        if let Some(node) = find_node(&mut self.matches, path)
            && let SmartRuleDraft::Group { any, .. } = inner_mut(node)
        {
            *any = !*any;
        }
    }

    /// Toggles negation on the node at `path`.
    pub fn toggle_not(&mut self, path: &[usize]) {
        let Some(node) = find_node(&mut self.matches, path) else {
            return;
        };
        let taken = std::mem::take(node);
        *node = match taken {
            SmartRuleDraft::Not(inner) => *inner,
            other => SmartRuleDraft::Not(Box::new(other)),
        };
    }

    /// Cycles the field of the condition at `path`.
    pub fn cycle_field(&mut self, path: &[usize]) {
        if let Some(condition) = self.condition_mut(path) {
            condition.field = condition.field.next();
            if !condition.field.ops().contains(&condition.op) {
                condition.op = condition.field.default_op();
            }
        }
    }

    /// Cycles the operator of the condition at `path`.
    pub fn cycle_op(&mut self, path: &[usize]) {
        if let Some(condition) = self.condition_mut(path) {
            condition.op = condition.op.next(condition.field.ops());
        }
    }

    /// Appends a default sort key.
    pub fn add_sort(&mut self) {
        self.sort.push(SmartSortDraft {
            by: SortBy::Title,
            desc: false,
        });
    }

    /// Cycles the sort key at `index`.
    pub fn cycle_sort(&mut self, index: usize) {
        if let Some(sort) = self.sort.get_mut(index) {
            sort.cycle();
        }
    }

    /// Toggles sort direction at `index`.
    pub fn toggle_sort_desc(&mut self, index: usize) {
        if let Some(sort) = self.sort.get_mut(index) {
            sort.toggle_desc();
        }
    }

    /// Removes the sort key at `index`.
    pub fn remove_sort(&mut self, index: usize) {
        if index < self.sort.len() {
            self.sort.remove(index);
        }
    }

    /// Cycles the limit mode.
    pub fn cycle_limit(&mut self) {
        self.limit.cycle();
    }

    fn group_mut(&mut self, path: &[usize]) -> Option<&mut Vec<SmartRuleDraft>> {
        match inner_mut(find_node(&mut self.matches, path)?) {
            SmartRuleDraft::Group { children, .. } => Some(children),
            SmartRuleDraft::Condition(_) | SmartRuleDraft::Not(_) => None,
        }
    }
}

fn find_node<'a>(rule: &'a mut SmartRuleDraft, path: &[usize]) -> Option<&'a mut SmartRuleDraft> {
    let mut node = rule;
    for &index in path {
        node = match inner_mut(node) {
            SmartRuleDraft::Group { children, .. } => children.get_mut(index)?,
            SmartRuleDraft::Condition(_) | SmartRuleDraft::Not(_) => return None,
        };
    }
    Some(node)
}

fn find_condition<'a>(
    rule: &'a mut SmartRuleDraft,
    path: &[usize],
) -> Option<&'a mut SmartConditionDraft> {
    match inner_mut(find_node(rule, path)?) {
        SmartRuleDraft::Condition(condition) => Some(condition),
        SmartRuleDraft::Group { .. } | SmartRuleDraft::Not(_) => None,
    }
}

fn inner_mut(rule: &mut SmartRuleDraft) -> &mut SmartRuleDraft {
    match rule {
        SmartRuleDraft::Not(inner) => inner_mut(inner),
        other => other,
    }
}

fn inner_ref(mut rule: &SmartRuleDraft) -> &SmartRuleDraft {
    while let SmartRuleDraft::Not(inner) = rule {
        rule = inner;
    }
    rule
}

const VALUE: &str = "common.smart_invalid_value";
const NUM: &str = "common.smart_invalid_number";

fn parse_i64(text: &str) -> Result<i64, &'static str> {
    text.trim().parse().map_err(|_| NUM)
}

fn parse_u32(text: &str) -> Result<u32, &'static str> {
    let value = parse_i64(text)?;
    u32::try_from(value).map_err(|_| NUM)
}

fn text_from_protocol(
    field: SmartField,
    matched: &TextMatch,
) -> (SmartField, SmartOp, String, String) {
    let op = match matched.op {
        TextOp::Is => SmartOp::Is,
        TextOp::IsNot => SmartOp::IsNot,
        TextOp::Contains => SmartOp::Contains,
        TextOp::NotContains => SmartOp::NotContains,
        TextOp::StartsWith => SmartOp::StartsWith,
        TextOp::EndsWith => SmartOp::EndsWith,
    };
    (field, op, matched.value.clone(), String::new())
}

fn number_from_protocol(
    field: SmartField,
    number: &NumberMatch,
) -> (SmartField, SmartOp, String, String) {
    match number {
        NumberMatch::Is { value } => (field, SmartOp::Is, value.to_string(), String::new()),
        NumberMatch::IsNot { value } => (field, SmartOp::IsNot, value.to_string(), String::new()),
        NumberMatch::LessThan { value } => {
            (field, SmartOp::LessThan, value.to_string(), String::new())
        }
        NumberMatch::GreaterThan { value } => (
            field,
            SmartOp::GreaterThan,
            value.to_string(),
            String::new(),
        ),
        NumberMatch::Between { from, to } => {
            (field, SmartOp::Between, from.to_string(), to.to_string())
        }
    }
}

fn date_from_protocol(
    field: SmartField,
    date: &DateMatch,
) -> (SmartField, SmartOp, String, String) {
    match date {
        DateMatch::InLast { days } => (field, SmartOp::InLast, days.to_string(), String::new()),
        DateMatch::NotInLast { days } => {
            (field, SmartOp::NotInLast, days.to_string(), String::new())
        }
        DateMatch::Before { at } => (field, SmartOp::Before, format_date_ms(*at), String::new()),
        DateMatch::After { at } => (field, SmartOp::After, format_date_ms(*at), String::new()),
    }
}

#[cfg(test)]
mod tests {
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
        editor.value_mut(&[0], false).clone_from(&"Jazz".to_owned());
        if let Some(condition) = editor.condition_mut(&[0]) {
            condition.field = SmartField::Genre;
            condition.op = SmartOp::Contains;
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
            condition.field = SmartField::Year;
            condition.op = SmartOp::Between;
            condition.value = "1960".to_owned();
            condition.to = "1969".to_owned();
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
    fn top_level_condition_is_wrapped_and_date_edits_apply() -> Result<(), &'static str> {
        let rules = SmartRules {
            matches: Rule::Where(Condition::LastPlayedAt(DateMatch::Before {
                at: 1_700_000_000_001,
            })),
            sort: Vec::new(),
            limit: None,
        };
        let mut editor = SmartEditor::from_rules(None, &rules);
        assert_eq!(
            editor.build_rules()?.matches,
            Rule::All(vec![Rule::Where(Condition::LastPlayedAt(
                DateMatch::Before {
                    at: 1_700_000_000_001
                }
            ))])
        );
        if let Some(condition) = editor.condition_mut(&[0]) {
            condition.value = "2023-11-15".to_owned();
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
    fn invalid_values_are_rejected() {
        let mut editor = SmartEditor::default();
        assert_eq!(editor.build_rules(), Err("common.smart_invalid_value"));
        if let Some(condition) = editor.condition_mut(&[0]) {
            condition.field = SmartField::Year;
            condition.op = SmartOp::Between;
            condition.value = "1970".to_owned();
            condition.to = "1960".to_owned();
        }
        assert_eq!(editor.build_rules(), Err("common.smart_invalid_number"));
    }
}
