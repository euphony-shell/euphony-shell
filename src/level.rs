use cosmic_text::Weight;

use crate::{
    canvas::Canvas,
    config::{BATTERY_LOW, LEVEL_SIZE, WRONG},
    text::{Align, Style, Text},
    theme::theme,
};

const EDGE: f32 = 24.0;
const TRACK_LEFT: f32 = 116.0;
const TRACK_RIGHT: f32 = 74.0;
const TRACK: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Sound(u32, bool),
    Microphone(bool),
    Brightness(u32),
    Charging(u32),
    Battery(u32),
    Low(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Louder,
    Quieter,
    Mute,
    Microphone,
    Brighter,
    Dimmer,
}

impl Key {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "louder" => Self::Louder,
            "quieter" => Self::Quieter,
            "mute" => Self::Mute,
            "microphone" => Self::Microphone,
            "brighter" => Self::Brighter,
            "dimmer" => Self::Dimmer,
            _ => return None,
        })
    }
}

impl Level {
    pub fn share(self) -> f32 {
        match self {
            Self::Sound(_, true) | Self::Microphone(true) => 0.0,
            Self::Microphone(false) => 1.0,
            Self::Sound(percent, false)
            | Self::Brightness(percent)
            | Self::Charging(percent)
            | Self::Battery(percent)
            | Self::Low(percent) => (percent as f32 / 100.0).min(1.0),
        }
    }

    fn words(self) -> (&'static str, String) {
        match self {
            Self::Sound(_, true) => ("Sound", "Muted".into()),
            Self::Sound(percent, false) => ("Sound", format!("{percent}%")),
            Self::Microphone(muted) => ("Microphone", if muted { "Off" } else { "On" }.into()),
            Self::Brightness(percent) => ("Brightness", format!("{percent}%")),
            Self::Charging(percent) => ("Charging", format!("{percent}%")),
            Self::Battery(percent) => ("On battery", format!("{percent}%")),
            Self::Low(percent) => ("Battery low", format!("{percent}%")),
        }
    }

    pub fn draw(
        self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        share: f32,
        opacity: f32,
    ) {
        let (width, height) = LEVEL_SIZE;
        let (left, right) = (center - width / 2.0, center + width / 2.0);
        let middle = top + height / 2.0;
        let (name, state) = self.words();
        let style = |align| Style {
            size: 13.0,
            weight: Weight::SEMIBOLD,
            color: theme().text,
            align,
            floating: false,
        };
        text.draw(
            canvas,
            name,
            (left + EDGE, middle),
            style(Align::Start),
            opacity,
        );
        let place = (right - TRACK_RIGHT / 2.0 - 2.0, middle);
        text.draw(canvas, &state, place, style(Align::Center), opacity);
        let track = width - TRACK_LEFT - TRACK_RIGHT;
        let frame = [left + TRACK_LEFT, middle - TRACK / 2.0, track, TRACK];
        canvas.panel(frame, TRACK / 2.0, theme().text, 0.16 * opacity);
        let limits = canvas.clip_area();
        let end = frame[0] + track * share.clamp(0.0, 1.0);
        canvas.clip([frame[0], limits[1], end, limits[3]]);
        let color = match self {
            Self::Low(_) => WRONG,
            _ => theme().accent,
        };
        canvas.panel(frame, TRACK / 2.0, color, opacity);
        canvas.clip(limits);
    }
}

impl Level {
    pub fn of_charge(old: Option<(u32, bool)>, new: Option<(u32, bool)>) -> Option<Self> {
        let ((before, was_plugged), (percent, plugged)) = (old?, new?);
        let crossed = |limit: &u32| before > *limit && percent <= *limit;
        match (was_plugged, plugged) {
            (false, true) => Some(Self::Charging(percent)),
            (true, false) if percent > BATTERY_LOW[0] => Some(Self::Battery(percent)),
            (true, false) => Some(Self::Low(percent)),
            (false, false) if BATTERY_LOW.iter().any(crossed) => Some(Self::Low(percent)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_battery_speaks_only_when_something_changed() {
        let tell = |old, new| Level::of_charge(Some(old), Some(new));
        assert_eq!(tell((50, false), (50, true)), Some(Level::Charging(50)));
        assert_eq!(tell((50, true), (50, false)), Some(Level::Battery(50)));
        assert_eq!(tell((12, true), (12, false)), Some(Level::Low(12)));
        assert_eq!(tell((21, false), (20, false)), Some(Level::Low(20)));
        assert_eq!(tell((20, false), (19, false)), None);
        assert_eq!(tell((11, false), (9, false)), Some(Level::Low(9)));
        assert_eq!(tell((40, true), (41, true)), None);
        assert_eq!(Level::of_charge(None, Some((5, false))), None);
    }

    #[test]
    fn muted_sound_shows_an_empty_track() {
        assert_eq!(Level::Sound(60, true).share(), 0.0);
        assert_eq!(Level::Sound(140, false).share(), 1.0);
        assert_eq!(Level::Brightness(25).share(), 0.25);
    }
}
