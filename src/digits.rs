use crate::{icons, image::Image};

pub const TALL: f32 = 256.0;
const DIGITS: [&str; 10] = [
    "M0 40A40 40 0 0 1 80 40V180A40 40 0 0 1 0 180Z",
    "M4 50L46 6V237",
    "M0 66V40A40 40 0 0 1 80 40V58C80 108 0 140 0 220H97",
    "M0 60V40A40 40 0 0 1 80 40V66A38 38 0 0 1 42 104H28M42 104A38 38 0 0 1 80 142V180A40 40 0 0 1 0 180V160",
    "M64 237V4L0 156V160H97",
    "M88 0H4V92H40A40 40 0 0 1 80 132V180A40 40 0 0 1 0 180V160",
    "M80 60V40A40 40 0 0 0 0 40V180A40 40 0 0 0 80 180V130A40 40 0 0 0 0 130",
    "M-17 0H78C52 70 34 140 30 237",
    "M40 0A36 36 0 0 1 76 36V68A36 36 0 0 1 4 68V36A36 36 0 0 1 40 0M40 104A40 40 0 0 1 80 144V180A40 40 0 0 1 0 180V144A40 40 0 0 1 40 104",
    "M0 160V180A40 40 0 0 0 80 180V40A40 40 0 0 0 0 40V90A40 40 0 0 0 80 90",
];

pub const LEFT: f32 = 36.0;
pub const WIDE: f32 = 154.0;
pub const COLON: f32 = 60.0;
pub const FAINTEST: f32 = 0.62;
pub const FOOT: f32 = 255.0;

pub fn room(digit: u8) -> f32 {
    if digit == 1 { 92.0 } else { 132.0 }
}

fn sketch(shape: &str, thick: u32, wide: f32, height: f32) -> Option<Image> {
    let left = -LEFT;
    let drawing = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{TALL}" viewBox="{left} -18 {wide} {TALL}" fill="none" stroke="url(#lit)" stroke-width="{thick}" stroke-miterlimit="8"><defs><linearGradient id="lit" gradientUnits="userSpaceOnUse" x1="0" y1="-18" x2="0" y2="238"><stop stop-color="#fff" stop-opacity="{FAINTEST}"/><stop offset="1" stop-color="#fff" stop-opacity=".88"/></linearGradient></defs>{shape}</svg>"##
    );
    icons::sketch(drawing.as_bytes(), height / TALL)
}

pub fn digit(digit: u8, height: f32) -> Option<Image> {
    let at = if digit == 1 { -6 } else { 0 };
    let shape = DIGITS[usize::from(digit)];
    let shape = format!(r#"<path transform="translate({at} 0)" d="{shape}"/>"#);
    sketch(&shape, 34, WIDE, height)
}

pub fn colon(height: f32) -> Option<Image> {
    let dot = |y| format!(r#"<circle cx="4" cy="{y}" r="18" fill="url(#lit)" stroke="none"/>"#);
    sketch(&(dot(74) + &dot(158)), 0, WIDE, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_the_time_can_be_drawn() {
        let inked = |image: &Image| image.pixels.iter().filter(|pixel| pixel[3] > 100).count();
        for name in 0..10 {
            let image = digit(name, 128.0).unwrap();
            assert_eq!(image.height, 128);
            assert!(inked(&image) > 700, "{name} is nearly empty");
            let edges = image.pixels.chunks(image.width);
            let cut = edges
                .map(|row| row[0][3].max(row[image.width - 1][3]))
                .max();
            assert_eq!(cut, Some(0), "{name} is cut off");
        }
        assert!(inked(&colon(128.0).unwrap()) > 300);
    }
}
