use crate::{
    config::{NOTCH_MOUTH, SWALLOW_AT},
    spring::fade,
};

pub fn mouth(screen_width: f32) -> [f32; 4] {
    let (width, height) = NOTCH_MOUTH;
    [(screen_width - width) / 2.0, 0.0, width, height]
}

pub fn centered(screen: (f32, f32), size: (f32, f32)) -> [f32; 4] {
    [
        ((screen.0 - size.0) / 2.0).round(),
        ((screen.1 - size.1) / 2.0).round(),
        size.0,
        size.1,
    ]
}

pub struct Funnel {
    pub top: f32,
    pub bottom: f32,
    window: [f32; 4],
    mouth: [f32; 4],
    pinch: f32,
}

impl Funnel {
    pub fn at(progress: f32, window: [f32; 4], mouth: [f32; 4]) -> Self {
        let phase = |start: f32, end: f32| fade((progress - start) / (end - start));
        let mix = |from: f32, to: f32, amount: f32| from + (to - from) * amount;
        Self {
            top: mix(window[1], mouth[1], phase(0.0, 0.65)),
            bottom: mix(window[1] + window[3], mouth[1] + mouth[3], phase(0.2, 1.0)),
            window,
            mouth,
            pinch: phase(0.0, 0.6),
        }
    }

    pub fn sides(&self, y: f32) -> (f32, f32) {
        let floor = self.window[1] + self.window[3];
        let nearness = 1.0 - ((y - self.mouth[1]) / (floor - self.mouth[1])).clamp(0.0, 1.0);
        let squeeze = fade(nearness) * self.pinch;
        let mix = |from: f32, to: f32| from + (to - from) * squeeze;
        (
            mix(self.window[0], self.mouth[0]),
            mix(
                self.window[0] + self.window[2],
                self.mouth[0] + self.mouth[2],
            ),
        )
    }
}

pub fn opacity_at(progress: f32) -> f32 {
    1.0 - fade((progress - SWALLOW_AT) / (1.0 - SWALLOW_AT))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1920.0, 1080.0);

    #[test]
    fn starts_as_the_window_and_ends_in_the_notch() {
        let window = centered(SCREEN, (1024.0, 768.0));
        let mouth = mouth(SCREEN.0);
        assert_eq!(window, [448.0, 156.0, 1024.0, 768.0]);
        let start = Funnel::at(0.0, window, mouth);
        assert_eq!((start.top, start.bottom), (156.0, 924.0));
        assert_eq!(start.sides(500.0), (448.0, 1472.0));
        let end = Funnel::at(1.0, window, mouth);
        assert_eq!((end.top, end.bottom), (0.0, mouth[3]));
        let (left, right) = end.sides(0.0);
        assert!((left - mouth[0]).abs() < 0.1 && (right - left - mouth[2]).abs() < 0.1);
        assert_eq!((opacity_at(0.0), opacity_at(1.0)), (1.0, 0.0));
    }

    #[test]
    fn moves_without_jumping() {
        for size in [(1920.0, 1080.0), (1024.0, 768.0), (300.0, 200.0)] {
            let window = centered(SCREEN, size);
            let mouth = mouth(SCREEN.0);
            let mut last = Funnel::at(0.0, window, mouth);
            for step in 1..=80 {
                let next = Funnel::at(step as f32 / 80.0, window, mouth);
                assert!(next.bottom > next.top + 1.0);
                assert!(next.top <= last.top && next.bottom <= last.bottom);
                assert!((next.bottom - last.bottom).abs() < 40.0);
                for y in (0..1080).step_by(60) {
                    let ((a, b), (c, d)) = (last.sides(y as f32), next.sides(y as f32));
                    assert!(c >= a && d <= b && d - c >= mouth[2] - 0.1);
                    assert!((c - a).abs() < 40.0);
                }
                last = next;
            }
        }
    }
}
