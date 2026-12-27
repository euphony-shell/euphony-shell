use euphony_ui::app::{Mods, Phase, Stroke};
use smithay_client_toolkit::seat::keyboard::Keysym;

use crate::term::{Modes, Mouse, MouseWords};

const TELL_APART: u8 = 1;
const TELL_PHASE: u8 = 2;
const TELL_OTHERS: u8 = 4;
const TELL_ALL: u8 = 8;
const TELL_WORDS: u8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Number(u16),
    Letter(u8),
    Code(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Down(u8),
    Up(u8),
    Move(Option<u8>),
}

fn named(sign: Keysym) -> Option<Way> {
    Some(match sign {
        Keysym::Escape => Way::Code(27),
        Keysym::Return => Way::Code(13),
        Keysym::Tab | Keysym::ISO_Left_Tab => Way::Code(9),
        Keysym::BackSpace => Way::Code(127),
        Keysym::Up | Keysym::KP_Up => Way::Letter(b'A'),
        Keysym::Down | Keysym::KP_Down => Way::Letter(b'B'),
        Keysym::Right | Keysym::KP_Right => Way::Letter(b'C'),
        Keysym::Left | Keysym::KP_Left => Way::Letter(b'D'),
        Keysym::KP_Begin => Way::Letter(b'E'),
        Keysym::End | Keysym::KP_End => Way::Letter(b'F'),
        Keysym::Home | Keysym::KP_Home => Way::Letter(b'H'),
        Keysym::Insert | Keysym::KP_Insert => Way::Number(2),
        Keysym::Delete | Keysym::KP_Delete => Way::Number(3),
        Keysym::Page_Up | Keysym::KP_Page_Up => Way::Number(5),
        Keysym::Page_Down | Keysym::KP_Page_Down => Way::Number(6),
        Keysym::F1 => Way::Letter(b'P'),
        Keysym::F2 => Way::Letter(b'Q'),
        Keysym::F3 => Way::Number(13),
        Keysym::F4 => Way::Letter(b'S'),
        Keysym::F5 => Way::Number(15),
        Keysym::F6 => Way::Number(17),
        Keysym::F7 => Way::Number(18),
        Keysym::F8 => Way::Number(19),
        Keysym::F9 => Way::Number(20),
        Keysym::F10 => Way::Number(21),
        Keysym::F11 => Way::Number(23),
        Keysym::F12 => Way::Number(24),
        _ => return None,
    })
}

fn rare(sign: Keysym) -> Option<u32> {
    Some(match sign {
        Keysym::Caps_Lock => 57358,
        Keysym::Scroll_Lock => 57359,
        Keysym::Num_Lock => 57360,
        Keysym::Print => 57361,
        Keysym::Pause => 57362,
        Keysym::Menu => 57363,
        Keysym::KP_Enter => 57414,
        Keysym::Shift_L => 57441,
        Keysym::Control_L => 57442,
        Keysym::Alt_L => 57443,
        Keysym::Super_L => 57444,
        Keysym::Shift_R => 57447,
        Keysym::Control_R => 57448,
        Keysym::Alt_R => 57449,
        Keysym::Super_R => 57450,
        Keysym::ISO_Level3_Shift => 57453,
        _ => {
            let raw = sign.raw();
            return match raw {
                0xffca..=0xffe0 => Some(raw - 0xffca + 57376),
                0xffb0..=0xffb9 => Some(raw - 0xffb0 + 57399),
                0xffae => Some(57409),
                0xffaf => Some(57410),
                0xffaa => Some(57411),
                0xffad => Some(57412),
                0xffab => Some(57413),
                0xffbd => Some(57415),
                0xffac => Some(57416),
                _ => None,
            };
        }
    })
}

fn is_held_key(sign: Keysym) -> bool {
    matches!(rare(sign), Some(57358..=57360 | 57441..=57454))
}

fn unshifted(letter: char, code: u32) -> char {
    const ROWS: [(u32, &str); 5] = [
        (2, "1234567890-="),
        (26, "[]"),
        (39, ";'`"),
        (43, "\\"),
        (51, ",./"),
    ];
    if letter.is_alphabetic() {
        return letter.to_lowercase().next().unwrap_or(letter);
    }
    let found = ROWS.iter().find_map(|(first, row)| {
        let index = code.checked_sub(*first)? as usize;
        row.chars().nth(index)
    });
    found.unwrap_or(letter)
}

fn mod_number(mods: Mods, locks: bool) -> u8 {
    u8::from(mods.shift)
        + 2 * u8::from(mods.alt)
        + 4 * u8::from(mods.control)
        + 8 * u8::from(mods.logo)
        + 64 * u8::from(locks && mods.caps)
        + 128 * u8::from(locks && mods.num)
}

fn controlled(letter: char) -> Option<u8> {
    Some(match letter {
        ' ' | '@' | '2' => 0,
        'a'..='z' | 'A'..='Z' | '[' | '\\' | ']' | '^' | '_' => letter as u8 & 0x1f,
        '3' => 0x1b,
        '4' => 0x1c,
        '5' => 0x1d,
        '6' | '~' | '`' => 0x1e,
        '7' | '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

pub fn encode(stroke: &Stroke, modes: &Modes, flags: u8) -> Vec<u8> {
    if stroke.phase == Phase::Up && flags & TELL_PHASE == 0 {
        return Vec::new();
    }
    if flags != 0 {
        apart(stroke, modes, flags)
    } else {
        plain(stroke, modes)
    }
}

fn with_words(stroke: &Stroke) -> Option<char> {
    let letter = stroke.sign.key_char();
    letter.filter(|letter| !letter.is_control())
}

fn sequence(way: Way, mods: u8, phase: &str, modes: &Modes) -> Vec<u8> {
    let number = mods.wrapping_add(1);
    let bare = mods == 0 && phase.is_empty();
    match way {
        Way::Letter(letter) => {
            let letter = char::from(letter);
            if !bare {
                return format!("\x1b[1;{number}{phase}{letter}").into_bytes();
            }
            let single = modes.arrows || matches!(letter, 'P'..='S');
            let mark = if single { 'O' } else { '[' };
            format!("\x1b{mark}{letter}").into_bytes()
        }
        Way::Number(code) if bare => format!("\x1b[{code}~").into_bytes(),
        Way::Number(code) => format!("\x1b[{code};{number}{phase}~").into_bytes(),
        Way::Code(code) if bare => format!("\x1b[{code}u").into_bytes(),
        Way::Code(code) => format!("\x1b[{code};{number}{phase}u").into_bytes(),
    }
}

fn plain(stroke: &Stroke, modes: &Modes) -> Vec<u8> {
    let mods = stroke.mods;
    let number = mod_number(mods, false);
    let escaped = |bytes: &[u8]| {
        let mut whole = Vec::with_capacity(bytes.len() + 1);
        if mods.alt {
            whole.push(0x1b);
        }
        whole.extend_from_slice(bytes);
        whole
    };
    let other = |code: u32| format!("\x1b[27;{};{code}~", number + 1).into_bytes();
    let sign = if stroke.sign == Keysym::KP_Enter {
        Keysym::Return
    } else {
        stroke.sign
    };
    match named(sign) {
        Some(Way::Code(code)) => {
            let tells = modes.other_keys > 0 && number > 0 && code != 27;
            return match code {
                9 if number == 1 => b"\x1b[Z".to_vec(),
                _ if tells && !(code == 127 && number <= 2) => other(code),
                9 if mods.shift => escaped(b"\x1b[Z"),
                13 if modes.newline => escaped(b"\r\n"),
                127 if mods.control => escaped(&[8]),
                _ => escaped(&[code as u8]),
            };
        }
        Some(Way::Number(13)) if number == 0 => return b"\x1bOR".to_vec(),
        Some(Way::Number(13)) => return format!("\x1b[1;{}R", number + 1).into_bytes(),
        Some(way) => return sequence(way, number, "", modes),
        None => {}
    }
    let Some(letter) = with_words(stroke) else {
        return stroke.words.as_bytes().to_vec();
    };
    if modes.other_keys == 2 && (mods.control || mods.alt) {
        return other(u32::from(letter));
    }
    if mods.control {
        return match controlled(letter) {
            Some(byte) => escaped(&[byte]),
            None if modes.other_keys == 1 => other(u32::from(letter)),
            None => escaped(letter.encode_utf8(&mut [0; 4]).as_bytes()),
        };
    }
    if stroke.words.is_empty() {
        escaped(letter.encode_utf8(&mut [0; 4]).as_bytes())
    } else {
        escaped(stroke.words.as_bytes())
    }
}

fn apart(stroke: &Stroke, modes: &Modes, flags: u8) -> Vec<u8> {
    let all = flags & TELL_ALL != 0;
    let phase = match stroke.phase {
        _ if flags & TELL_PHASE == 0 => "",
        Phase::Down => "",
        Phase::Again => ":2",
        Phase::Up => ":3",
    };
    let mods = mod_number(stroke.mods, true);
    let firm = mod_number(stroke.mods, false);
    let up = stroke.phase == Phase::Up;
    if let Some(way) = named(stroke.sign) {
        if let Way::Code(code @ (9 | 13 | 127)) = way
            && !all
        {
            if firm == 0 {
                return if up { Vec::new() } else { vec![code as u8] };
            }
            return sequence(way, firm, phase, modes);
        }
        return sequence(way, mods, phase, modes);
    }
    let held = is_held_key(stroke.sign);
    if held && !all {
        return Vec::new();
    }
    let letter = with_words(stroke);
    let keypad = rare(stroke.sign).filter(|_| !held);
    let bare = firm & !1 == 0;
    if !all && bare && letter.is_some() {
        return if up {
            Vec::new()
        } else if stroke.words.is_empty() {
            letter.into_iter().collect::<String>().into_bytes()
        } else {
            stroke.words.as_bytes().to_vec()
        };
    }
    if !all && stroke.sign == Keysym::KP_Enter && firm == 0 {
        return if up { Vec::new() } else { vec![13] };
    }
    if held {
        let code = rare(stroke.sign).unwrap_or_default();
        return sequence(Way::Code(code), mods, phase, modes);
    }
    let Some(code) = keypad.or(letter.map(|letter| u32::from(unshifted(letter, stroke.code))))
    else {
        let words = if up { "" } else { stroke.words };
        return words.as_bytes().to_vec();
    };
    if flags & (TELL_APART | TELL_ALL) == 0 {
        return plain(stroke, modes);
    }
    let mods = if all || letter.is_none() { mods } else { firm };
    let shifted = letter.filter(|letter| {
        flags & TELL_OTHERS != 0 && stroke.mods.shift && u32::from(*letter) != code
    });
    let shifted = shifted.map_or_else(String::new, |letter| format!(":{}", u32::from(letter)));
    let words: Vec<String> = if all && flags & TELL_WORDS != 0 && !up && bare {
        let letters = stroke.words.chars().filter(|letter| !letter.is_control());
        letters
            .map(|letter| u32::from(letter).to_string())
            .collect()
    } else {
        Vec::new()
    };
    let number = mods.wrapping_add(1);
    if !words.is_empty() {
        let middle = if mods == 0 && phase.is_empty() {
            String::new()
        } else {
            format!("{number}{phase}")
        };
        return format!("\x1b[{code}{shifted};{middle};{}u", words.join(":")).into_bytes();
    }
    if mods == 0 && phase.is_empty() {
        return format!("\x1b[{code}{shifted}u").into_bytes();
    }
    format!("\x1b[{code}{shifted};{number}{phase}u").into_bytes()
}

pub fn mouse(
    press: Press,
    (x, y): (usize, usize),
    pixels: (usize, usize),
    mods: Mods,
    modes: &Modes,
) -> Vec<u8> {
    let wanted = match (modes.mouse, press) {
        (Mouse::Off, _) | (Mouse::Press, Press::Move(_)) => false,
        (Mouse::Drag, Press::Move(button)) => button.is_some(),
        _ => true,
    };
    if !wanted {
        return Vec::new();
    }
    let held = 4 * u8::from(mods.shift) + 8 * u8::from(mods.alt) + 16 * u8::from(mods.control);
    let button = match press {
        Press::Down(button) | Press::Up(button) => button,
        Press::Move(button) => 32 + button.unwrap_or(3),
    };
    let up = matches!(press, Press::Up(_));
    let last = if up { 'm' } else { 'M' };
    match modes.mouse_words {
        MouseWords::Sgr => {
            format!("\x1b[<{};{};{}{last}", button + held, x + 1, y + 1).into_bytes()
        }
        MouseWords::Pixels => {
            let (x, y) = pixels;
            format!("\x1b[<{};{x};{y}{last}", button + held).into_bytes()
        }
        words => {
            let button = if up { 3 } else { button };
            let mut bytes = vec![0x1b, b'[', b'M', 32 + button + held];
            for place in [x, y] {
                let place = place as u32 + 33;
                match words {
                    MouseWords::Utf8 if place < 2048 => {
                        let letter = char::from_u32(place).unwrap_or(' ');
                        bytes.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                    MouseWords::Old if place < 256 => bytes.push(place as u8),
                    _ => return Vec::new(),
                }
            }
            bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        shift: false,
        alt: false,
        control: false,
        logo: false,
        caps: false,
        num: false,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        ..NONE
    };
    const CONTROL: Mods = Mods {
        control: true,
        ..NONE
    };
    const ALT: Mods = Mods { alt: true, ..NONE };

    fn key(
        sign: Keysym,
        words: &str,
        mods: Mods,
        phase: Phase,
        modes: &Modes,
        flags: u8,
    ) -> String {
        let stroke = Stroke {
            sign,
            code: 0,
            words,
            mods,
            phase,
        };
        String::from_utf8(encode(&stroke, modes, flags)).unwrap()
    }

    #[test]
    fn plain_keys() {
        let modes = Modes::default();
        let key = |sign, words, mods| key(sign, words, mods, Phase::Down, &modes, 0);
        let pairs = [
            (Keysym::a, "a", NONE, "a"),
            (Keysym::A, "A", SHIFT, "A"),
            (Keysym::eacute, "é", NONE, "é"),
            (Keysym::a, "\u{1}", CONTROL, "\u{1}"),
            (Keysym::space, "\0", CONTROL, "\0"),
            (Keysym::bracketleft, "", CONTROL, "\x1b"),
            (Keysym::a, "a", ALT, "\x1ba"),
            (Keysym::Return, "\r", NONE, "\r"),
            (Keysym::KP_Enter, "\r", NONE, "\r"),
            (Keysym::Return, "\r", ALT, "\x1b\r"),
            (Keysym::Tab, "\t", NONE, "\t"),
            (Keysym::ISO_Left_Tab, "", SHIFT, "\x1b[Z"),
            (Keysym::BackSpace, "\u{8}", NONE, "\u{7f}"),
            (Keysym::BackSpace, "\u{8}", CONTROL, "\u{8}"),
            (Keysym::Escape, "\x1b", NONE, "\x1b"),
            (Keysym::Up, "", NONE, "\x1b[A"),
            (Keysym::Left, "", CONTROL, "\x1b[1;5D"),
            (Keysym::Delete, "", NONE, "\x1b[3~"),
            (Keysym::Page_Up, "", SHIFT, "\x1b[5;2~"),
            (Keysym::F1, "", NONE, "\x1bOP"),
            (Keysym::F3, "", NONE, "\x1bOR"),
            (Keysym::F5, "", NONE, "\x1b[15~"),
            (Keysym::F12, "", CONTROL, "\x1b[24;5~"),
            (Keysym::KP_5, "5", NONE, "5"),
            (Keysym::Shift_L, "", SHIFT, ""),
        ];
        for (sign, words, mods, wanted) in pairs {
            assert_eq!(key(sign, words, mods), wanted, "{sign:?} {mods:?}");
        }
    }

    #[test]
    fn keys_follow_the_modes() {
        let arrows = Modes {
            arrows: true,
            ..Modes::default()
        };
        assert_eq!(key(Keysym::Up, "", NONE, Phase::Down, &arrows, 0), "\x1bOA");
        assert_eq!(
            key(Keysym::Up, "", SHIFT, Phase::Down, &arrows, 0),
            "\x1b[1;2A"
        );
        let others = Modes {
            other_keys: 2,
            ..Modes::default()
        };
        let key = |sign, words, mods| key(sign, words, mods, Phase::Down, &others, 0);
        assert_eq!(key(Keysym::Return, "\r", SHIFT), "\x1b[27;2;13~");
        assert_eq!(key(Keysym::i, "\t", CONTROL), "\x1b[27;5;105~");
        assert_eq!(key(Keysym::A, "A", SHIFT), "A");
    }

    #[test]
    fn keys_can_be_told_apart() {
        let modes = Modes::default();
        let down = |sign, words, mods, flags| key(sign, words, mods, Phase::Down, &modes, flags);
        assert_eq!(down(Keysym::a, "a", NONE, 1), "a");
        assert_eq!(down(Keysym::i, "\t", CONTROL, 1), "\x1b[105;5u");
        assert_eq!(down(Keysym::Escape, "\x1b", NONE, 1), "\x1b[27u");
        assert_eq!(down(Keysym::Return, "\r", NONE, 1), "\r");
        assert_eq!(down(Keysym::Return, "\r", SHIFT, 1), "\x1b[13;2u");
        assert_eq!(down(Keysym::Up, "", NONE, 1), "\x1b[A");
        assert_eq!(down(Keysym::F3, "", NONE, 1), "\x1b[13~");
        assert_eq!(down(Keysym::a, "a", NONE, 8), "\x1b[97u");
        assert_eq!(down(Keysym::A, "A", SHIFT, 8 | 16), "\x1b[97;2;65u");
        assert_eq!(down(Keysym::a, "a", NONE, 8 | 16), "\x1b[97;;97u");
        assert_eq!(down(Keysym::A, "A", SHIFT, 4 | 8), "\x1b[97:65;2u");
        assert_eq!(down(Keysym::Shift_L, "", NONE, 8), "\x1b[57441u");
        assert_eq!(down(Keysym::Shift_L, "", NONE, 1), "");
        let phase = |sign, words, phase, flags| key(sign, words, NONE, phase, &modes, flags);
        assert_eq!(phase(Keysym::a, "", Phase::Up, 1), "");
        assert_eq!(phase(Keysym::a, "", Phase::Up, 3), "");
        assert_eq!(phase(Keysym::a, "", Phase::Up, 11), "\x1b[97;1:3u");
        assert_eq!(phase(Keysym::Up, "", Phase::Again, 3), "\x1b[1;1:2A");
        assert_eq!(phase(Keysym::a, "a", Phase::Again, 3), "a");
    }

    #[test]
    fn the_mouse_is_told_only_when_asked() {
        let mut modes = Modes::default();
        let at = |press, modes: &Modes| mouse(press, (4, 9), (40, 90), NONE, modes);
        assert!(at(Press::Down(0), &modes).is_empty());
        modes.mouse = Mouse::Press;
        assert_eq!(at(Press::Down(0), &modes), b"\x1b[M %*");
        assert_eq!(at(Press::Up(0), &modes), b"\x1b[M#%*");
        assert!(at(Press::Move(Some(0)), &modes).is_empty());
        modes.mouse = Mouse::Drag;
        modes.mouse_words = MouseWords::Sgr;
        assert_eq!(at(Press::Move(Some(0)), &modes), b"\x1b[<32;5;10M");
        assert!(at(Press::Move(None), &modes).is_empty());
        assert_eq!(at(Press::Up(2), &modes), b"\x1b[<2;5;10m");
        modes.mouse = Mouse::Move;
        assert_eq!(at(Press::Move(None), &modes), b"\x1b[<35;5;10M");
        modes.mouse_words = MouseWords::Pixels;
        assert_eq!(at(Press::Down(64), &modes), b"\x1b[<64;40;90M");
        modes.mouse_words = MouseWords::Old;
        let far = mouse(Press::Down(0), (400, 0), (0, 0), NONE, &modes);
        assert!(far.is_empty());
    }
}
