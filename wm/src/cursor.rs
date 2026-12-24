use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::Transform,
};

const SHAPE: [&str; 17] = [
    "#...........",
    "##..........",
    "#o#.........",
    "#oo#........",
    "#ooo#.......",
    "#oooo#......",
    "#ooooo#.....",
    "#oooooo#....",
    "#ooooooo#...",
    "#oooooooo#..",
    "#ooooooooo#.",
    "#oooooo#####",
    "#ooo#oo#....",
    "#oo##oo#....",
    "#o#..#oo#...",
    "##...#oo#...",
    "......##....",
];

pub fn pixels() -> (Vec<u8>, (usize, usize)) {
    let pixels = SHAPE
        .iter()
        .flat_map(|row| row.bytes())
        .flat_map(|cell| match cell {
            b'#' => [20, 16, 16, 255],
            b'o' => [250, 246, 246, 255],
            _ => [0; 4],
        })
        .collect();
    (pixels, (SHAPE[0].len(), SHAPE.len()))
}

pub fn arrow() -> MemoryRenderBuffer {
    let (pixels, (width, height)) = pixels();
    MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Argb8888,
        (width as i32, height as i32),
        1,
        Transform::Normal,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_of_the_arrow_has_the_same_width() {
        assert!(SHAPE.iter().all(|row| row.len() == SHAPE[0].len()));
    }
}
