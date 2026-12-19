use opentui::prelude::*;

use claveso_core::i18n::Locale;

use crate::overlays::{OverlayBody, OverlayView};
use crate::screens::Row;
use crate::theme::{Palette, metrics};

pub(crate) struct OverlayBox {
    pub(crate) layer: View,
    pub(crate) frame: View,
    pub(crate) hint: Text,
    pub(crate) list: Select,
    pub(crate) sign_in: View,
    pub(crate) sign_in_labels: [Text; 4],
    pub(crate) url: Input,
    pub(crate) user: Input,
    pub(crate) pass: Input,
    pub(crate) label: Input,
    pub(crate) prompt: View,
    pub(crate) prompt_label: Text,
    pub(crate) prompt_input: Input,
}

impl OverlayBox {
    pub(crate) fn build(app: &App) -> Self {
        let hint = Text::new(app, "").height(1).truncate(true);
        let list = Select::new(app)
            .show_description(true)
            .show_indicator(true)
            .show_scroll_indicator(true)
            .grow(1.0);
        let input = |placeholder: &str| Input::new(app).placeholder(placeholder).height(1);
        let url = input("http://127.0.0.1:3000");
        let user = Input::new(app).height(1);
        let pass = Input::new(app).height(1);
        let label = Input::new(app).height(1);
        let sign_in_labels = [
            Text::new(app, ""),
            Text::new(app, ""),
            Text::new(app, ""),
            Text::new(app, ""),
        ];
        let sign_in = View::new(app).gap(1).visible(false);
        for (caption, field) in sign_in_labels.iter().zip([&url, &user, &pass, &label]) {
            sign_in.add(&View::new(app).child(caption).child(field));
        }
        let prompt_label = Text::new(app, "").height(1);
        let prompt_input = Input::new(app).height(1);
        let prompt = View::new(app)
            .gap(1)
            .visible(false)
            .child(&prompt_label)
            .child(&prompt_input);
        let frame = View::new(app)
            .width(metrics::OVERLAY_W)
            .height(metrics::OVERLAY_LIST_H)
            .border(BorderStyle::Single)
            .padding(1)
            .gap(1)
            .child(&hint)
            .child(&list)
            .child(&sign_in)
            .child(&prompt);
        let layer = View::new(app)
            .absolute()
            .position(Edge::Top, 0)
            .position(Edge::Left, 0)
            .size(Length::percent(100.0), Length::percent(100.0))
            .justify(Justify::Center)
            .align_items(Align::Center)
            .z_index(100)
            .visible(false)
            .child(&frame);
        Self {
            layer,
            frame,
            hint,
            list,
            sign_in,
            sign_in_labels,
            url,
            user,
            pass,
            label,
            prompt,
            prompt_label,
            prompt_input,
        }
    }

    pub(crate) fn style(&self, p: Palette) {
        self.frame.bg(p.panel).border_color(p.fg);
        self.hint.fg(p.soft);
        self.prompt_label.fg(p.soft);
        for caption in &self.sign_in_labels {
            caption.fg(p.soft);
        }
        for field in self.inputs().into_iter().chain([&self.prompt_input]) {
            field
                .colors(p.fg, p.panel)
                .focused_colors(p.fg, p.panel)
                .placeholder_color(p.faint);
        }
        self.list
            .colors(p.fg, p.well)
            .focused_colors(p.fg, p.well)
            .selected_colors(p.fg, p.well)
            .description_colors(p.faint, p.soft);
    }

    pub(crate) const fn inputs(&self) -> [&Input; 4] {
        [&self.url, &self.user, &self.pass, &self.label]
    }

    /// Renders `view`; `opened` resets per-overlay state such as the prompt value and selection.
    pub(crate) fn render(&self, l: Locale, view: Option<&OverlayView>, opened: bool, follow: bool) {
        let Some(view) = view else {
            self.layer.visible(false);
            return;
        };
        let captions = [
            l.t("common.server_url"),
            l.t("common.username"),
            l.t("common.password"),
            l.t("common.profile_label"),
        ];
        for (caption, text) in self.sign_in_labels.iter().zip(captions) {
            caption.set_text(text.to_string());
        }
        self.user
            .placeholder(l.t("common.username_placeholder").to_string());
        self.pass
            .placeholder(l.t("common.password_placeholder").to_string());
        self.label
            .placeholder(l.t("common.profile_label_placeholder").to_string());
        self.prompt_input
            .placeholder(l.t("common.playlist_name_placeholder").to_string());
        self.layer.visible(true);
        self.frame.title(view.title.clone());
        self.hint.set_text(view.hint.clone());
        let list_visible = matches!(view.body, OverlayBody::List { .. });
        self.list.visible(list_visible);
        self.sign_in
            .visible(matches!(view.body, OverlayBody::SignIn));
        self.prompt
            .visible(matches!(view.body, OverlayBody::Prompt { .. }));
        match &view.body {
            OverlayBody::List { rows, highlight } => {
                self.frame.height(metrics::OVERLAY_LIST_H);
                let selected = self.list.selected();
                let has_desc = rows.iter().any(|row| !row.desc.is_empty());
                self.list
                    .show_description(has_desc)
                    .options(rows.iter().map(Row::option));
                let target = match (opened, follow, highlight) {
                    (_, true, Some(idx)) | (true, _, Some(idx)) => *idx,
                    (true, _, None) => 0,
                    _ => selected,
                };
                self.list.select(target.min(rows.len().saturating_sub(1)));
            }
            OverlayBody::SignIn => {
                self.frame.height(metrics::OVERLAY_SIGN_IN_H);
            }
            OverlayBody::Prompt { label, value } => {
                self.frame.height(metrics::OVERLAY_PROMPT_H);
                self.prompt_label.set_text(label.clone());
                if opened {
                    self.prompt_input.set_value(value);
                }
            }
        }
    }
}
