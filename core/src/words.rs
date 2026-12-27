pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn pairs(words: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let pairs = words.as_bytes().chunks(2);
    pairs
        .map(|pair| {
            let [high, low] = pair else {
                return None;
            };
            u8::try_from(digit(*high)? << 4 | digit(*low)?).ok()
        })
        .collect()
}

pub fn from_hex(words: &str) -> Option<String> {
    String::from_utf8(pairs(words)?).ok()
}

pub fn percent(words: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(words.len());
    let mut rest = words;
    while let Some(at) = rest.find('%') {
        bytes.extend_from_slice(&rest.as_bytes()[..at]);
        bytes.extend(pairs(rest.get(at + 1..at + 3)?)?);
        rest = &rest[at + 3..];
    }
    bytes.extend_from_slice(rest.as_bytes());
    String::from_utf8(bytes)
        .ok()
        .filter(|words| !words.contains('\0'))
}

pub fn base64(words: &str) -> Option<Vec<u8>> {
    let words = words.trim_end_matches('=');
    let mut bytes = Vec::with_capacity(words.len() * 3 / 4);
    let (mut held, mut bits) = (0_u32, 0);
    for byte in words.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_read_back() {
        assert_eq!(from_hex("544e").as_deref(), Some("TN"));
        assert_eq!(hex(b"TN"), "544e");
        assert_eq!(from_hex("5"), None);
        assert_eq!(from_hex("zz"), None);
        assert_eq!(percent("/a%20b/%C3%A9").as_deref(), Some("/a b/é"));
        assert_eq!(percent("/a%2"), None);
        assert_eq!(percent("/a%00"), None);
        assert_eq!(percent("/a%é"), None);
        assert_eq!(base64("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(base64("aGk").as_deref(), Some(&b"hi"[..]));
        assert_eq!(base64("a b"), None);
    }
}
