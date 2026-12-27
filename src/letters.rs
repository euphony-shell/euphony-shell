use std::{
    ffi::{c_char, c_int, c_uint},
    sync::Once,
};

const MOST_IN_CLUSTER: usize = 64;
const LC_CTYPE: c_int = 0;

unsafe extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    fn wcwidth(letter: c_uint) -> c_int;
}

pub fn width(letter: char) -> usize {
    match letter {
        ' '..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{2ff}' => 1,
        '\u{2500}'..='\u{259f}' | '\u{e000}'..='\u{f8ff}' => 1,
        _ => {
            static READY: Once = Once::new();
            READY.call_once(|| unsafe {
                setlocale(LC_CTYPE, c"C.UTF-8".as_ptr());
            });
            usize::try_from(unsafe { wcwidth(u32::from(letter)) }).unwrap_or(1)
        }
    }
}

pub fn joins(before: &str, letter: char) -> bool {
    if before.len() > MOST_IN_CLUSTER {
        return width(letter) == 0;
    }
    let flag = |letter: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&letter);
    match letter {
        '\u{1f3fb}'..='\u{1f3ff}' => before.chars().next().is_some_and(|first| width(first) == 2),
        _ if width(letter) == 0 => true,
        _ if flag(letter) => before.chars().count() == 1 && before.chars().all(flag),
        _ => before.ends_with('\u{200d}') && !letter.is_ascii(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_the_width_other_programs_expect() {
        let widths = [
            ('a', 1),
            ('é', 1),
            ('日', 2),
            ('한', 2),
            ('🎉', 2),
            ('─', 1),
            ('\u{e0b0}', 1),
            ('\u{301}', 0),
            ('\u{200d}', 0),
            ('\u{fe0f}', 0),
        ];
        for (letter, wanted) in widths {
            assert_eq!(width(letter), wanted, "{letter:?}");
        }
    }

    #[test]
    fn letters_that_belong_together_join() {
        assert!(joins("e", '\u{301}'));
        assert!(joins("👩\u{200d}", '🚀'));
        assert!(joins("👍", '🏽'));
        assert!(!joins("a", '🏽'));
        assert!(joins("🇮", '🇩'));
        assert!(!joins("🇮🇩", '🇮'));
        assert!(!joins("a", 'b'));
        assert!(!joins("👩\u{200d}", 'b'));
    }
}
