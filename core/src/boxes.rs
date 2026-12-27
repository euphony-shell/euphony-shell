const FINE: usize = 4;
const NONE: u8 = 0;
const LIGHT: u8 = 1;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

const ARMS: &[u8; 512] = b"\
0011002211002200\
0000000000000000\
0000000000000000\
0101010202010202\
0110012002100220\
1001100220012002\
1010102020102020\
1101110221011201\
2201210212022202\
1110112021101210\
2210212012202220\
0111012101120122\
0211022102120222\
1011102110121022\
2011202120122022\
1111112111121122\
2111121122112121\
2112122112122122\
1222222122122222\
0000000000000000\
0033330001030301\
0303013003100330\
1003300130031030\
3010303011033301\
3303113033103330\
0133031103331033\
3011303311333311\
3333000000000000\
0000000000000000\
0010100000010100\
0020200000020200\
0012120000212100";

#[derive(Clone, Copy)]
struct Room {
    width: f32,
    height: f32,
    light: f32,
}

pub fn draws(letter: char) -> bool {
    matches!(letter,
        '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}' | '\u{e0b0}'..='\u{e0b7}')
}

pub fn mask(letter: char, (width, height): (i32, i32)) -> Vec<u8> {
    let (across, down) = (width as f32, height as f32);
    let room = Room {
        width: across,
        height: down,
        light: (down / 14.0).round().max(1.0),
    };
    let code = u32::from(letter);
    match letter {
        '\u{256d}'..='\u{2570}' => arc(room, code - 0x256d),
        '\u{2571}'..='\u{2573}' => {
            let slope = across.hypot(down);
            fill(room, |x, y| {
                let rising = ((x / across + y / down - 1.0) * across * down / slope).abs();
                let falling = ((x / across - y / down) * across * down / slope).abs();
                let near = room.light / 2.0;
                letter != '\u{2572}' && rising <= near || letter != '\u{2571}' && falling <= near
            })
        }
        '\u{2500}'..='\u{257f}' => lines(room, code - 0x2500),
        '\u{2580}'..='\u{259f}' => block(room, code - 0x2580),
        '\u{2800}'..='\u{28ff}' => dots(room, code - 0x2800),
        _ => arrow(room, code - 0xe0b0),
    }
}

fn fill(room: Room, inside: impl Fn(f32, f32) -> bool) -> Vec<u8> {
    let (width, height) = (room.width as usize, room.height as usize);
    let mut mask = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut hits = 0;
            for part in 0..FINE * FINE {
                let at =
                    |whole: usize, part: usize| whole as f32 + (part as f32 + 0.5) / FINE as f32;
                hits += usize::from(inside(at(x, part % FINE), at(y, part / FINE)));
            }
            mask.push((hits * 255 / (FINE * FINE)) as u8);
        }
    }
    mask
}

fn arms(index: u32) -> [u8; 4] {
    let start = index as usize * 4;
    let mut arms = [0; 4];
    for (arm, digit) in arms.iter_mut().zip(&ARMS[start..start + 4]) {
        *arm = digit - b'0';
    }
    arms
}

fn dashes(index: u32) -> Option<(f32, [u8; 4])> {
    let look = |count: f32, first: u32| {
        let weight = if (index - first).is_multiple_of(2) {
            LIGHT
        } else {
            HEAVY
        };
        let arms = if index - first < 2 {
            [NONE, NONE, weight, weight]
        } else {
            [weight, weight, NONE, NONE]
        };
        Some((count, arms))
    };
    match index {
        0x04..=0x07 => look(3.0, 0x04),
        0x08..=0x0b => look(4.0, 0x08),
        0x4c..=0x4f => look(2.0, 0x4c),
        _ => None,
    }
}

fn lines(room: Room, index: u32) -> Vec<u8> {
    let light = room.light;
    let heavy = light * 2.0 + if light < 2.0 { 1.0 } else { 0.0 };
    let gap = light + (room.width / 8.0).round().max(1.0);
    let dashed = dashes(index);
    let [up, down, left, right] = dashed.map_or_else(|| arms(index), |(_, arms)| arms);
    let center = |whole: f32| ((whole - light) / 2.0).floor() + light / 2.0;
    let (cx, cy) = (center(room.width), center(room.height));
    let half = |weight: u8| {
        if weight == HEAVY {
            heavy / 2.0
        } else {
            light / 2.0
        }
    };
    let mut bars: Vec<[f32; 4]> = Vec::new();
    let mut arm = |weight: u8, other: u8, sides: [u8; 2], place: fn(f32, f32) -> (f32, f32)| {
        let widest = sides.map(|side| match side {
            NONE => 0.0,
            HEAVY => heavy / 2.0,
            _ => light / 2.0,
        });
        let widest = widest[0].max(widest[1]).max(half(weight).min(half(other)));
        let long = room.width.max(room.height);
        let mut bar = |start: f32, aside: f32, thick: f32| {
            let (x1, y1) = place(start, aside - thick);
            let (x2, y2) = place(long, aside + thick);
            bars.push([x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)]);
        };
        match weight {
            NONE => {}
            DOUBLE => {
                for (index, aside) in [(0, -gap), (1, gap)] {
                    let start = match (sides[index], sides[1 - index]) {
                        (DOUBLE, _) => gap - light / 2.0,
                        (NONE, DOUBLE) => -gap - light / 2.0,
                        _ => -light / 2.0,
                    };
                    bar(start, aside, light / 2.0);
                }
            }
            _ => {
                let start = match sides {
                    [DOUBLE, DOUBLE] if other == NONE => gap - light / 2.0,
                    [DOUBLE, _] | [_, DOUBLE] if other == NONE => -gap - light / 2.0,
                    _ => -widest,
                };
                bar(start, 0.0, half(weight));
            }
        }
    };
    arm(up, down, [left, right], |along, aside| (aside, -along));
    arm(down, up, [left, right], |along, aside| (aside, along));
    arm(left, right, [up, down], |along, aside| (-along, aside));
    arm(right, left, [up, down], |along, aside| (along, aside));
    let shut = |place: f32, whole: f32| {
        dashed.is_some_and(|(count, _)| {
            let part = whole / count;
            place % part >= part - (part / 3.0).max(1.0)
        })
    };
    let across = up == NONE;
    fill(room, |x, y| {
        let gone = if across {
            shut(x, room.width)
        } else {
            shut(y, room.height)
        };
        let (x, y) = (x - cx, y - cy);
        let within = |[left, top, right, bottom]: &[f32; 4]| {
            x >= *left && x <= *right && y >= *top && y <= *bottom
        };
        !gone && bars.iter().any(within)
    })
}

fn arc(room: Room, index: u32) -> Vec<u8> {
    let light = room.light;
    let center = |whole: f32| ((whole - light) / 2.0).floor() + light / 2.0;
    let (cx, cy) = (center(room.width), center(room.height));
    let radius = cx.min(cy).min(room.width - cx);
    let rightward = matches!(index, 0 | 3);
    let downward = index < 2;
    fill(room, |x, y| {
        let x = if rightward { x - cx } else { cx - x };
        let y = if downward { y - cy } else { cy - y };
        let near = light / 2.0;
        if x >= radius {
            return y.abs() <= near;
        }
        if y >= radius {
            return x.abs() <= near;
        }
        let far = (radius - x).hypot(radius - y);
        (far - radius).abs() <= near
    })
}

fn block(room: Room, index: u32) -> Vec<u8> {
    let (width, height) = (room.width, room.height);
    let part = |whole: f32, eighths: u32| (whole * eighths as f32 / 8.0).round();
    let shade = |share: u8| vec![share; (width * height) as usize];
    match index {
        0 => fill(room, |_, y| y < part(height, 4)),
        1..=8 => {
            let top = height - part(height, index);
            fill(room, |_, y| y >= top)
        }
        9..=0xf => {
            let right = part(width, 0x10 - index);
            fill(room, |x, _| x < right)
        }
        0x10 => fill(room, |x, _| x >= part(width, 4)),
        0x11 => shade(64),
        0x12 => shade(128),
        0x13 => shade(191),
        0x14 => fill(room, |_, y| y < part(height, 1)),
        0x15 => {
            let left = width - part(width, 1).max(1.0);
            fill(room, |x, _| x >= left)
        }
        _ => {
            const QUARTERS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let quarters = QUARTERS[index as usize - 0x16];
            let (cx, cy) = (part(width, 4), part(height, 4));
            fill(room, |x, y| {
                let quarter = u8::from(x >= cx) + 2 * u8::from(y >= cy);
                quarters & (1 << quarter) != 0
            })
        }
    }
}

fn dots(room: Room, bits: u32) -> Vec<u8> {
    const ORDER: [(u32, u32); 8] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (1, 0),
        (1, 1),
        (1, 2),
        (0, 3),
        (1, 3),
    ];
    let (across, down) = (room.width / 2.0, room.height / 4.0);
    let radius = (across.min(down) * 0.3).max(0.7);
    fill(room, |x, y| {
        let column = (x / across) as u32;
        let row = (y / down) as u32;
        let set = ORDER.iter().position(|place| *place == (column, row));
        if !set.is_some_and(|bit| bits & (1 << bit) != 0) {
            return false;
        }
        let (cx, cy) = ((column as f32 + 0.5) * across, (row as f32 + 0.5) * down);
        (x - cx).hypot(y - cy) <= radius
    })
}

fn arrow(room: Room, index: u32) -> Vec<u8> {
    let (width, height) = (room.width, room.height);
    let leftward = index % 4 >= 2;
    let thin = index % 2 == 1;
    let round = index >= 4;
    let light = room.light;
    fill(room, |x, y| {
        let x = if leftward { width - x } else { x };
        let far = (y - height / 2.0).abs() / (height / 2.0);
        let reach = if round {
            width * (1.0 - far * far).max(0.0).sqrt()
        } else {
            width * (1.0 - far)
        };
        let edge = if thin { reach - light * 1.4 } else { 0.0 };
        x <= reach && x >= edge
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: (i32, i32) = (8, 17);

    fn edges(letter: char) -> [bool; 4] {
        let mask = mask(letter, CELL);
        let (width, height) = (CELL.0 as usize, CELL.1 as usize);
        let hit = |x: usize, y: usize| mask[y * width + x] > 100;
        [
            (0..width).any(|x| hit(x, 0)),
            (0..width).any(|x| hit(x, height - 1)),
            (0..height).any(|y| hit(0, y)),
            (0..height).any(|y| hit(width - 1, y)),
        ]
    }

    #[test]
    fn lines_reach_exactly_the_edges_they_should() {
        let pairs = [
            ('─', [false, false, true, true]),
            ('│', [true, true, false, false]),
            ('┌', [false, true, false, true]),
            ('┘', [true, false, true, false]),
            ('├', [true, true, false, true]),
            ('┼', [true; 4]),
            ('╋', [true; 4]),
            ('═', [false, false, true, true]),
            ('╔', [false, true, false, true]),
            ('╝', [true, false, true, false]),
            ('╬', [true; 4]),
            ('╠', [true, true, false, true]),
            ('╤', [false, true, true, true]),
            ('╒', [false, true, false, true]),
            ('╭', [false, true, false, true]),
            ('╮', [false, true, true, false]),
            ('╯', [true, false, true, false]),
            ('╰', [true, false, false, true]),
            ('╴', [false, false, true, false]),
            ('╷', [false, true, false, false]),
            ('╼', [false, false, true, true]),
            ('█', [true; 4]),
            ('▀', [true, false, true, true]),
            ('▖', [false, true, true, false]),
            ('▝', [true, false, false, true]),
            ('▟', [true, true, true, true]),
        ];
        for (letter, wanted) in pairs {
            assert_eq!(edges(letter), wanted, "{letter}");
        }
    }

    #[test]
    fn neighbours_meet_at_the_same_height() {
        let column = |letter: char, x: usize| {
            let mask = mask(letter, CELL);
            let width = CELL.0 as usize;
            (0..CELL.1 as usize)
                .map(|y| mask[y * width + x])
                .collect::<Vec<_>>()
        };
        for right in ['┤', '┐', '╮', '╯', '┬', '┼'] {
            let pairs = column('─', 7).into_iter().zip(column(right, 0));
            let most = pairs.map(|(one, other)| one.abs_diff(other)).max();
            assert!(most.unwrap() < 20, "{right}");
        }
        for right in ['╣', '╗', '╬', '╦'] {
            assert_eq!(column('═', 7), column(right, 0), "{right}");
        }
        assert_eq!(column('━', 7), column('┫', 0));
    }

    #[test]
    fn every_letter_draws_something_at_any_size() {
        let letters = ('\u{2500}'..='\u{259f}')
            .chain('\u{2801}'..='\u{28ff}')
            .chain('\u{e0b0}'..='\u{e0b7}');
        for letter in letters {
            assert!(draws(letter));
            for cell in [(5, 9), CELL, (20, 41)] {
                let mask = mask(letter, cell);
                assert_eq!(mask.len(), (cell.0 * cell.1) as usize);
                assert!(
                    mask.iter().any(|covered| *covered > 40),
                    "{letter} {cell:?}"
                );
            }
        }
    }
}
