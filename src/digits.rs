use crate::{icons, image::Image};

const TALL: f32 = 256.0;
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

pub fn draw(time: &str, height: f32) -> Option<Image> {
    let mut x = 20;
    let mut shapes = String::new();
    for letter in time.chars() {
        let Some(digit) = letter.to_digit(10) else {
            for y in [74, 158] {
                let at = x + 4;
                shapes += &format!(
                    r#"<circle cx="{at}" cy="{y}" r="18" fill="url(#lit)" stroke="none"/>"#
                );
            }
            x += 60;
            continue;
        };
        let narrow = digit == 1;
        let at = if narrow { x - 6 } else { x };
        let shape = DIGITS[digit as usize];
        shapes += &format!(r#"<path transform="translate({at} 0)" d="{shape}"/>"#);
        x += if narrow { 92 } else { 132 };
    }
    let width = x - 14;
    let drawing = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{TALL}" viewBox="0 -18 {width} {TALL}" fill="none" stroke="url(#lit)" stroke-width="34" stroke-miterlimit="8"><defs><linearGradient id="lit" gradientUnits="userSpaceOnUse" x1="0" y1="-18" x2="0" y2="238"><stop stop-color="#fff" stop-opacity=".62"/><stop offset="1" stop-color="#fff" stop-opacity=".88"/></linearGradient></defs>{shapes}</svg>"##
    );
    icons::sketch(drawing.as_bytes(), height / TALL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_time_can_be_drawn() {
        for digit in 0..10 {
            let image = draw(&format!("{digit}:{digit}"), 128.0).unwrap();
            assert_eq!(image.height, 128);
            let inked = image.pixels.iter().filter(|pixel| pixel[3] > 100).count();
            assert!(inked > 1500, "{digit} is nearly empty: {inked}");
        }
        assert!(draw("21:17", 330.0).unwrap().width > draw("11:11", 330.0).unwrap().width);
    }
}
