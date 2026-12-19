use std::cell::Cell;

use claveso_core::waveform;
use opentui::prelude::*;

const GLYPHS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

pub(crate) struct WaveformBar {
    peaks: Vec<u8>,
    ratio: f64,
    played: Color,
    rest: Color,
    width: Cell<u32>,
    dragging: bool,
    on_scrub: Option<Box<dyn Fn(f64)>>,
}

impl Default for WaveformBar {
    fn default() -> Self {
        Self {
            peaks: Vec::new(),
            ratio: 0.0,
            played: Color::rgb(0, 0, 0),
            rest: Color::rgb(0, 0, 0),
            width: Cell::new(0),
            dragging: false,
            on_scrub: None,
        }
    }
}

impl WaveformBar {
    pub(crate) fn matches(&self, peaks: &[u8], ratio: f64, played: Color, rest: Color) -> bool {
        self.peaks == peaks
            && self.ratio.to_bits() == ratio.to_bits()
            && self.played == played
            && self.rest == rest
    }

    pub(crate) fn set(&mut self, peaks: &[u8], ratio: f64, played: Color, rest: Color) {
        self.peaks.clear();
        self.peaks.extend_from_slice(peaks);
        self.ratio = ratio;
        self.played = played;
        self.rest = rest;
    }

    pub(crate) fn on_scrub(&mut self, handler: impl Fn(f64) + 'static) {
        self.on_scrub = Some(Box::new(handler));
    }

    fn report(&self, column: i32) {
        let width = self.width.get();
        if width == 0 {
            return;
        }
        let last = i32::try_from(width - 1).unwrap_or(i32::MAX);
        let ratio = (f64::from(column.clamp(0, last)) + 0.5) / f64::from(width);
        if let Some(handler) = &self.on_scrub {
            handler(ratio);
        }
    }
}

impl Component for WaveformBar {
    fn paint(&self, painter: &mut Painter<'_>) {
        let width = painter.width();
        self.width.set(width);
        if width == 0 || self.peaks.is_empty() {
            return;
        }
        let columns = usize::try_from(width).unwrap_or(0);
        let played = self.ratio.clamp(0.0, 1.0) * f64::from(width);
        let mut before = String::new();
        let mut after = String::new();
        for (index, peak) in waveform::bars(&self.peaks, columns).iter().enumerate() {
            let level = (usize::from(*peak) * (GLYPHS.len() - 1) + 127) / 255;
            let glyph = GLYPHS[level.min(GLYPHS.len() - 1)];
            let center = f64::from(u32::try_from(index).unwrap_or(u32::MAX)) + 0.5;
            if center <= played {
                before.push(glyph);
            } else {
                after.push(glyph);
            }
        }
        if !before.is_empty() {
            painter.text(0, 0, &before, Style::new().fg(self.played));
        }
        if !after.is_empty() {
            let x = i32::try_from(before.chars().count()).unwrap_or(i32::MAX);
            painter.text(x, 0, &after, Style::new().fg(self.rest));
        }
    }

    fn mouse(&mut self, _cx: &mut Cx<'_>, event: &MouseEvent, local: (i32, i32)) -> bool {
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.dragging = true;
                self.report(local.0);
                true
            }
            MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
                if self.dragging =>
            {
                self.report(local.0);
                if matches!(event.kind, MouseEventKind::Up(MouseButton::Left)) {
                    self.dragging = false;
                }
                true
            }
            _ => false,
        }
    }
}
