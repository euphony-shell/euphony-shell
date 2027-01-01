use std::time::Duration;

use crate::{music::Track, spring::Spring};

const GLIDE: (f32, f32) = (0.26, 1.0);
const LEAP: f32 = 0.012;

pub struct Slider {
    held: Option<f32>,
    pub slip: Spring,
}

impl Default for Slider {
    fn default() -> Self {
        Self {
            held: None,
            slip: Spring::tuned(GLIDE.0, GLIDE.1),
        }
    }
}

pub fn share_of(track: &Track) -> Option<f32> {
    let length = track.length.filter(|length| !length.is_zero())?;
    Some(track.passed()?.div_duration_f32(length).clamp(0.0, 1.0))
}

impl Slider {
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub fn hold(&mut self, track: &Track, share: f32) {
        let share = share.clamp(0.0, 1.0);
        if self.held.is_none() {
            self.slip.nudge(share_of(track).unwrap_or(share) - share);
        }
        self.held = Some(share);
    }

    pub fn release(&mut self, track: &Track) -> Option<Duration> {
        Some(track.length?.mul_f32(self.held.take()?))
    }

    pub fn follow(&mut self, before: &Track, now: &Track) {
        let same = before.key == now.key && before.song == now.song;
        if same && self.is_held() {
            return;
        }
        let shown = self.held.take().or_else(|| share_of(before));
        if let Some((shown, share)) = shown.zip(share_of(now))
            && (shown - share).abs() > LEAP
        {
            self.slip.nudge(shown - share);
        }
    }

    pub fn forget(&mut self) {
        self.held = None;
    }

    pub fn passed(&self, track: &Track) -> Option<Duration> {
        match (self.held, track.length) {
            (Some(share), Some(length)) => Some(length.mul_f32(share)),
            _ => track.passed(),
        }
    }

    pub fn share(&self, track: &Track) -> Option<f32> {
        let share = self.held.or_else(|| share_of(track))?;
        Some((share + self.slip.value).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::music::Song;

    fn track(title: &str, place: u64) -> Track {
        Track {
            key: 1,
            players: Vec::new(),
            song: Song {
                title: title.into(),
                ..Song::default()
            },
            art: None,
            playing: false,
            goes_back: true,
            goes_on: true,
            seeks: true,
            length: Some(Duration::from_secs(100)),
            place: Some((Duration::from_secs(place), Instant::now())),
        }
    }

    fn near(slider: &Slider, track: &Track, share: f32) -> bool {
        (slider.share(track).unwrap() - share).abs() < 0.001
    }

    #[test]
    fn the_line_never_leaps() {
        let mut slider = Slider::default();
        let before = track("One", 20);
        slider.hold(&before, 0.8);
        assert!(near(&slider, &before, 0.2));
        let told = slider.passed(&before).unwrap();
        assert!(told.abs_diff(Duration::from_secs(80)) < Duration::from_millis(1));
        for _ in 0..300 {
            slider.slip.step(1.0 / 60.0);
        }
        assert!(near(&slider, &before, 0.8));
        slider.hold(&before, 0.6);
        assert!(near(&slider, &before, 0.6));
        let place = slider.release(&before).unwrap();
        assert!(place.abs_diff(Duration::from_secs(60)) < Duration::from_millis(1));
        slider.slip.jump(0.0);
        slider.follow(&track("One", 60), &track("One", 10));
        assert!(near(&slider, &track("One", 10), 0.6));
    }

    #[test]
    fn a_new_song_takes_the_line_out_of_the_hand() {
        let mut slider = Slider::default();
        let before = track("One", 20);
        slider.hold(&before, 0.5);
        slider.follow(&before, &track("One", 21));
        assert!(slider.is_held());
        slider.follow(&before, &track("Two", 0));
        assert_eq!(slider.release(&before), None);
    }
}
