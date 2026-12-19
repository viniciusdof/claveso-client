use claveso_core::Command;
use claveso_core::protocol::{Lyrics, LyricsText};
use rune::{El, TextStyle, col, el, text};

use crate::state::AppState;
use crate::theme::space;
use claveso_core::format as fmt;

#[derive(Clone, Copy)]
pub(crate) struct LyricsStyle {
    pub(crate) line: TextStyle,
    pub(crate) active: TextStyle,
    pub(crate) gap: f32,
}

pub(crate) fn lyrics_lines(
    state: &AppState,
    key: &'static str,
    lyrics: Option<&Lyrics>,
    style: LyricsStyle,
) -> El {
    let p = state.palette();
    let out = col().key(key).gap(style.gap);
    let Some(lyrics) = lyrics else {
        return out.child(
            text(state.locale().t("common.no_lyrics").to_string())
                .font(style.line)
                .color(p.faint),
        );
    };
    match &lyrics.text {
        LyricsText::Synced { lines } => {
            let pos = state.snapshot.current_position_ms().unwrap_or(0);
            let active = fmt::active_lyric_index(lines, pos);
            lines.iter().enumerate().fold(out, |acc, (idx, line)| {
                let is_active = active == Some(idx);
                let start_ms = line.start_ms;
                acc.child(
                    el().key(format!("{key}-{idx}"))
                        .role("button")
                        .label(line.text.clone())
                        .on_press(move |s: &mut AppState| {
                            s.dispatch(Command::Seek {
                                position_ms: start_ms,
                            });
                        })
                        .child(
                            text(line.text.clone())
                                .font(if is_active { style.active } else { style.line })
                                .color(if is_active { p.fg } else { p.faint })
                                .wrap(),
                        ),
                )
            })
        }
        LyricsText::Plain { lines } => lines.iter().fold(out, |acc, line| {
            acc.child(text(line.clone()).font(style.line).color(p.soft).wrap())
        }),
    }
}

pub(crate) const POPOVER_LYRICS: LyricsStyle = LyricsStyle {
    line: crate::theme::TYPE_CAPTION,
    active: crate::theme::TYPE_BODY_BOLD,
    gap: space::MD,
};

pub(crate) const PAGE_LYRICS: LyricsStyle = LyricsStyle {
    line: crate::theme::TYPE_LYRIC,
    active: crate::theme::TYPE_LYRIC_ACTIVE,
    gap: space::LG,
};
