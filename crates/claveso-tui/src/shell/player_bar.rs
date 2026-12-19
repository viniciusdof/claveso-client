use claveso_core::AppSnapshot;
use claveso_core::format as fmt;
use claveso_core::protocol::Repeat;
use opentui::prelude::*;

use super::waveform::WaveformBar;
use crate::state::{AppState, Popover};
use crate::theme::{Palette, metrics};

// OpenTUI clamps the thumb to at least one range unit, so a 0..1 range draws a half-full bar.
const IDLE_RANGE: f64 = 100.0;

pub(crate) struct PlayerBar {
    pub(crate) bar: View,
    pub(crate) play: Text,
    pub(crate) prev: Text,
    pub(crate) next: Text,
    pub(crate) shuffle: Text,
    pub(crate) repeat: Text,
    pub(crate) elapsed: Text,
    pub(crate) progress: Slider,
    pub(crate) waveform: Custom<WaveformBar>,
    pub(crate) total: Text,
    pub(crate) volume: Text,
    pub(crate) now_playing: Text,
    pub(crate) add: Text,
    pub(crate) info: Text,
    pub(crate) lyrics: Text,
    pub(crate) queue: Text,
    pub(crate) devices: Text,
}

impl PlayerBar {
    pub(crate) fn build(app: &App) -> Self {
        let play = Text::new(app, "").bold();
        let prev = Text::new(app, "[⏮]");
        let next = Text::new(app, "[⏭]");
        let shuffle = Text::new(app, "");
        let repeat = Text::new(app, "");
        let elapsed = Text::new(app, "00:00").width(metrics::TIME_W);
        let progress = Slider::new(app)
            .horizontal()
            .range(0.0, IDLE_RANGE)
            .height(1)
            .grow(1.0)
            .max_width(metrics::PROGRESS_MAX_W);
        let waveform = Custom::new(app, WaveformBar::default())
            .height(1)
            .grow(1.0)
            .max_width(metrics::PROGRESS_MAX_W)
            .visible(false);
        let total = Text::new(app, "00:00").width(metrics::TIME_W);
        let volume = Text::new(app, "");
        let now_playing = Text::new(app, "").truncate(true).grow(1.0);
        let add = Text::new(app, "[+]");
        let info = Text::new(app, "[i]");
        let lyrics = Text::new(app, "");
        let queue = Text::new(app, "");
        let devices = Text::new(app, "");

        let transport = View::new(app)
            .row()
            .gap(1)
            .align_items(Align::Center)
            .height(1)
            .child(&play)
            .child(&prev)
            .child(&next)
            .child(&shuffle)
            .child(&repeat)
            .child(&elapsed)
            .child(&progress)
            .child(&waveform)
            .child(&total)
            .child(&volume);
        let details = View::new(app)
            .row()
            .gap(1)
            .align_items(Align::Center)
            .height(1)
            .child(&now_playing)
            .child(&add)
            .child(&info)
            .child(&lyrics)
            .child(&queue)
            .child(&devices);
        let bar = View::new(app)
            .height(metrics::PLAYER_BAR_H)
            .border(BorderStyle::Single)
            .padding_x(1)
            .child(&transport)
            .child(&details);
        Self {
            bar,
            play,
            prev,
            next,
            shuffle,
            repeat,
            elapsed,
            progress,
            waveform,
            total,
            volume,
            now_playing,
            add,
            info,
            lyrics,
            queue,
            devices,
        }
    }

    pub(crate) fn style(&self, p: Palette) {
        self.progress.colors(p.accent, p.line);
        for text in [&self.prev, &self.next, &self.elapsed, &self.add, &self.info] {
            text.fg(p.soft);
        }
        self.total.fg(p.faint);
    }

    pub(crate) fn render(&self, state: &AppState) {
        let p = state.palette();
        let snap = &state.snapshot;
        let l = snap.ui.locale();
        let session = &snap.connect.session;
        let playing = state.is_playing();
        self.bar
            .bg(p.well)
            .border_color(if playing { p.accent } else { p.line });
        self.play
            .set_text(if playing {
                format!("[⏸ {}]", l.t("common.pause"))
            } else {
                format!("[▶ {}]", l.t("common.play"))
            })
            .fg(p.fg)
            .bold();
        self.shuffle
            .set_text(format!("[⤮ {}]", l.t("common.shuffle")))
            .fg(if session.shuffle.is_some() {
                p.accent
            } else {
                p.faint
            });
        let (repeat, repeat_color) = match session.repeat {
            Repeat::Off => (l.t("common.repeat"), p.faint),
            Repeat::All => (l.t("common.repeat_all"), p.accent),
            Repeat::One => (l.t("common.repeat_one"), p.accent),
        };
        self.repeat
            .set_text(format!("[↻ {repeat}]"))
            .fg(repeat_color);
        self.volume
            .set_text(format!(
                "[V {} {:>3}%]",
                l.t("tui.player.volume"),
                session.volume
            ))
            .fg(open_color(state, Popover::Volume, p, false));
        self.lyrics
            .set_text(format!("[L {}]", l.t("common.lyrics")))
            .fg(open_color(state, Popover::Lyrics, p, false));
        self.queue
            .set_text(format!(
                "[Q {} {}]",
                l.t("common.queue"),
                session.queue.len()
            ))
            .fg(open_color(state, Popover::Queue, p, false));
        self.devices
            .set_text(format!(
                "[D {} {}]",
                l.t("common.devices"),
                snap.connect.devices.len()
            ))
            .fg(open_color(
                state,
                Popover::Devices,
                p,
                session.active_device.is_some(),
            ));

        let buffering = if snap.playback.buffering {
            format!("  · {}", l.t("common.buffering"))
        } else {
            String::new()
        };
        let Some(track) = &snap.now_playing.track else {
            self.now_playing
                .set_text(l.t("common.nothing_playing").to_string())
                .fg(p.faint);
            self.elapsed.set_text("00:00");
            self.total.set_text("00:00");
            self.progress
                .range(0.0, IDLE_RANGE)
                .set_value(0.0)
                .visible(true);
            self.waveform.visible(false);
            return;
        };
        let single = l.t("common.single").to_string();
        let album = track
            .album
            .as_ref()
            .map_or(single.as_str(), |a| a.title.as_str());
        self.now_playing.set_text(vec![
            track.title.clone().fg(p.fg).bold(),
            "  ·  ".fg(p.faint),
            fmt::artists(l, &track.artists).fg(p.soft),
            format!("  ·  {album}{buffering}").fg(p.faint),
        ]);
        let dur_ms = fmt::track_duration_ms(track).max(1);
        let pos_ms = state
            .scrub
            .map_or_else(|| snap.current_position_ms().unwrap_or(0), |(ms, _)| ms)
            .min(dur_ms);
        self.elapsed.set_text(fmt::duration_ms(pos_ms));
        self.total.set_text(fmt::duration_ms(dur_ms));
        self.progress
            .range(0.0, f64::from(u32::try_from(dur_ms).unwrap_or(u32::MAX)))
            .set_value(f64::from(u32::try_from(pos_ms).unwrap_or(u32::MAX)));
        self.render_waveform(snap, p, pos_ms, dur_ms);
    }

    fn render_waveform(&self, snap: &AppSnapshot, p: Palette, pos_ms: u64, dur_ms: u64) {
        let peaks = snap
            .now_playing
            .waveform
            .as_ref()
            .map(|waveform| waveform.peaks.as_slice())
            .filter(|peaks| !peaks.is_empty());
        let Some(peaks) = peaks else {
            self.waveform.visible(false);
            self.progress.visible(true);
            return;
        };
        let ratio = f64::from(u32::try_from(pos_ms).unwrap_or(u32::MAX))
            / f64::from(u32::try_from(dur_ms).unwrap_or(u32::MAX).max(1));
        self.progress.visible(false);
        self.waveform.visible(true);
        let unchanged = self
            .waveform
            .with(|bar| bar.matches(peaks, ratio, p.accent, p.faint));
        if !unchanged {
            self.waveform
                .update(|bar| bar.set(peaks, ratio, p.accent, p.faint));
        }
    }
}

fn open_color(state: &AppState, target: Popover, p: Palette, highlighted: bool) -> Color {
    if state.popover == Some(target) || highlighted {
        p.accent
    } else {
        p.soft
    }
}
