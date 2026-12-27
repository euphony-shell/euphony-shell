use crate::{app::Point, image::Image, sheet::Frame};

const REACH: f32 = 18.0;
const TILE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Right,
    Left,
    Mirror,
    Cut(Frame),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cutter {
    pub area: Frame,
    grip: Option<([bool; 4], Point, Frame)>,
}

impl Default for Cutter {
    fn default() -> Self {
        Self {
            area: [0.0, 0.0, 1.0, 1.0],
            grip: None,
        }
    }
}

fn cut([x, y, width, height]: Frame, size: (u32, u32)) -> [u32; 4] {
    let part = |from: f32, long: f32, whole: u32| {
        let long = ((whole as f32 * long).round() as u32).clamp(1, whole);
        (
            ((whole as f32 * from).round() as u32).min(whole - long),
            long,
        )
    };
    let (left, across) = part(x, width, size.0);
    let (top, down) = part(y, height, size.1);
    [left, top, across, down]
}

pub fn mirrored(image: &Image, [across, down]: [bool; 2]) -> Image {
    let mut pixels = Vec::with_capacity(image.pixels.len());
    for row in 0..image.height {
        let row = if down { image.height - 1 - row } else { row };
        let line = image.line(row);
        if across {
            pixels.extend(line.iter().rev());
        } else {
            pixels.extend_from_slice(line);
        }
    }
    Image {
        pixels,
        width: image.width,
        height: image.height,
    }
}

impl Step {
    pub fn back(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
            step => step,
        }
    }

    pub fn size(self, (width, height): (u32, u32)) -> (u32, u32) {
        match self {
            Self::Right | Self::Left => (height, width),
            Self::Mirror => (width, height),
            Self::Cut(part) => {
                let [_, _, width, height] = cut(part, (width, height));
                (width, height)
            }
        }
    }

    pub fn apply(self, image: &Image) -> Image {
        let (width, height) = (image.width, image.height);
        let turned = |at: fn((usize, usize), (usize, usize)) -> usize| {
            let mut pixels = vec![[0; 4]; image.pixels.len()];
            for (band, lines) in pixels.chunks_mut(height * TILE).enumerate() {
                for left in (0..height).step_by(TILE) {
                    let right = (left + TILE).min(height);
                    for (row, line) in lines.chunks_mut(height).enumerate() {
                        let row = band * TILE + row;
                        for (column, pixel) in (left..right).zip(&mut line[left..right]) {
                            *pixel = image.pixels[at((row, column), (width, height))];
                        }
                    }
                }
            }
            Image {
                pixels,
                width: height,
                height: width,
            }
        };
        match self {
            Self::Right => {
                turned(|(row, column), (width, height)| (height - 1 - column) * width + row)
            }
            Self::Left => turned(|(row, column), (width, _)| column * width + width - 1 - row),
            Self::Mirror => mirrored(image, [true, false]),
            Self::Cut(part) => {
                let part = cut(part, (width as u32, height as u32));
                let [left, top, across, down] = part.map(|it| it as usize);
                let lines = (top..top + down).map(|row| &image.line(row)[left..left + across]);
                Image {
                    pixels: lines.flatten().copied().collect(),
                    width: across,
                    height: down,
                }
            }
        }
    }

    fn filter(self) -> String {
        match self {
            Self::Right => "transpose=clock".into(),
            Self::Left => "transpose=cclock".into(),
            Self::Mirror => "hflip".into(),
            Self::Cut([x, y, width, height]) => format!(
                "crop=w='max(1,round(iw*{width}))':h='max(1,round(ih*{height}))':\
                 x='min(round(iw*{x}),iw-ow)':y='min(round(ih*{y}),ih-oh)':exact=1"
            ),
        }
    }
}

pub fn filters(steps: &[Step]) -> String {
    let filters: Vec<String> = steps.iter().map(|step| step.filter()).collect();
    filters.join(",")
}

pub fn has_cut(steps: &[Step]) -> bool {
    steps.iter().any(|step| matches!(step, Step::Cut(_)))
}

pub fn changes(steps: &[Step]) -> bool {
    let (mut turns, mut mirror) = (0, false);
    for step in steps {
        match step {
            Step::Cut(_) => return true,
            Step::Mirror => (turns, mirror) = ((4 - turns) % 4, !mirror),
            Step::Right => turns = (turns + 1) % 4,
            Step::Left => turns = (turns + 3) % 4,
        }
    }
    turns != 0 || mirror
}

impl Cutter {
    pub fn is_whole(&self) -> bool {
        self.area == [0.0, 0.0, 1.0, 1.0]
    }

    pub fn on(&self, [x, y, width, height]: Frame) -> Frame {
        let [left, top, across, down] = self.area;
        [
            x + left * width,
            y + top * height,
            across * width,
            down * height,
        ]
    }

    pub fn sides(&self, at: Point, frame: Frame) -> Option<[bool; 4]> {
        if let Some((sides, ..)) = self.grip {
            return Some(sides);
        }
        let [x, y, width, height] = self.on(frame);
        let near = |at: f32, from: f32, long: f32| {
            let (first, last) = ((at - from).abs(), (at - from - long).abs());
            let within = at > from - REACH && at < from + long + REACH;
            within.then_some([first < REACH && first <= last, last < REACH && last < first])
        };
        let ([left, right], [top, bottom]) = (near(at.0, x, width)?, near(at.1, y, height)?);
        Some([left, top, right, bottom])
    }

    pub fn grab(&mut self, at: Point, frame: Frame) {
        if let Some(sides) = self.sides(at, frame) {
            self.grip = Some((sides, at, self.area));
        }
    }

    pub fn drag(&mut self, at: Point, frame: Frame, least: f32) {
        let Some((sides, from, area)) = self.grip else {
            return;
        };
        let moved = [(at.0 - from.0) / frame[2], (at.1 - from.1) / frame[3]];
        let free = sides == [false; 4];
        for axis in 0..2 {
            let least = (least / frame[2 + axis]).min(1.0);
            let (start, end) = (area[axis], area[axis] + area[2 + axis]);
            let (start, end) = if free {
                let start = (start + moved[axis]).clamp(0.0, 1.0 - area[2 + axis]);
                (start, start + area[2 + axis])
            } else if sides[axis] {
                let start = (start + moved[axis]).clamp(0.0, (end - least).max(0.0));
                (start, end)
            } else if sides[2 + axis] {
                let end = (end + moved[axis]).clamp((start + least).min(1.0), 1.0);
                (start, end)
            } else {
                continue;
            };
            self.area[axis] = start;
            self.area[2 + axis] = end - start;
        }
    }

    pub fn drop_it(&mut self) {
        self.grip = None;
    }

    pub fn is_held(&self) -> bool {
        self.grip.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Image {
        Image {
            pixels: (0..6).map(|at| [at, 0, 0, 255]).collect(),
            width: 3,
            height: 2,
        }
    }

    fn seen(image: &Image) -> (usize, usize, Vec<u8>) {
        let pixels = image.pixels.iter().map(|pixel| pixel[0]).collect();
        (image.width, image.height, pixels)
    }

    #[test]
    fn pictures_turn_mirror_and_are_cut() {
        let image = image();
        let done = |step: Step| seen(&step.apply(&image));
        assert_eq!(done(Step::Right), (2, 3, vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(done(Step::Left), (2, 3, vec![2, 5, 1, 4, 0, 3]));
        assert_eq!(done(Step::Mirror), (3, 2, vec![2, 1, 0, 5, 4, 3]));
        let part = Step::Cut([1.0 / 3.0, 0.5, 2.0 / 3.0, 0.5]);
        assert_eq!(done(part), (2, 1, vec![4, 5]));
        assert_eq!(part.size((3, 2)), (2, 1));
        assert_eq!(Step::Cut([0.99, 0.99, 0.0, 0.0]).size((3, 2)), (1, 1));
        let there = Step::Right.apply(&image);
        assert_eq!(seen(&Step::Right.back().apply(&there)), seen(&image));
        let over = mirrored(&image, [true, true]);
        let twice = Step::Right.apply(&there);
        assert_eq!(seen(&over), seen(&twice));
    }

    #[test]
    fn steps_that_undo_each_other_change_nothing() {
        use Step::{Cut, Left, Mirror, Right};
        for steps in [
            &[][..],
            &[Right, Left],
            &[Right; 4],
            &[Mirror, Mirror],
            &[Mirror, Right, Mirror, Right],
        ] {
            assert!(!changes(steps), "{steps:?}");
        }
        for steps in [&[Right][..], &[Mirror, Right, Right], &[Cut([0.0; 4])]] {
            assert!(changes(steps), "{steps:?}");
        }
    }

    #[test]
    fn the_part_to_keep_never_leaves_the_picture() {
        let frame = [100.0, 50.0, 400.0, 200.0];
        let mut cutter = Cutter::default();
        let mut pull = |from: Point, to: Point| {
            cutter.grab(from, frame);
            cutter.drag(to, frame, 40.0);
            cutter.drop_it();
            cutter.area.map(|part| (part * 1000.0).round() / 1000.0)
        };
        assert_eq!(
            pull((100.0, 50.0), (200.0, 100.0)),
            [0.25, 0.25, 0.75, 0.75]
        );
        assert_eq!(pull((500.0, 150.0), (400.0, 0.0)), [0.25, 0.25, 0.5, 0.75]);
        assert_eq!(pull((300.0, 180.0), (900.0, -90.0)), [0.5, 0.0, 0.5, 0.75]);
        assert_eq!(pull((300.0, 100.0), (900.0, 100.0)), [0.9, 0.0, 0.1, 0.75]);
        assert_eq!(pull((20.0, 20.0), (400.0, 90.0)), [0.9, 0.0, 0.1, 0.75]);
    }
}
