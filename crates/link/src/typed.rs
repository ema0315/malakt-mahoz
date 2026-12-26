use super::Key;
use anyhow::{ensure, Result};
use malakt_words::say;
use sha2::{Digest, Sha256};

const LETTERS: &[u8; 29] = b"0123456789ACDEFGHJKMNPQRTVWXY";
const LENGTH: usize = 16;
const PORTS: std::ops::RangeInclusive<u16> = 47_910..=47_999;

#[cfg(any(feature = "host", not(any(target_os = "ios", target_os = "android"))))]
pub fn fresh() -> Result<String> {
    let mut text = String::new();
    while text.len() < LENGTH {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)
            .map_err(|_| anyhow::anyhow!(say!("登録のコードを作れませんでした")))?;
        let even = bytes
            .iter()
            .map(|byte| usize::from(*byte))
            .filter(|byte| *byte < 256 / LETTERS.len() * LETTERS.len());
        text.extend(even.map(|byte| char::from(LETTERS[byte % LETTERS.len()])));
    }
    text.truncate(LENGTH);
    Ok(spaced(&text))
}

pub fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            'Z' => '2',
            'S' => '5',
            'B' => '8',
            'U' => 'V',
            c => c,
        })
        .collect()
}

pub fn spaced(text: &str) -> String {
    let all: Vec<char> = letters(text)
        .chars()
        .filter(|c| c.is_ascii() && LETTERS.contains(&(*c as u8)))
        .take(LENGTH)
        .collect();
    let parts: Vec<String> = all.chunks(4).map(|part| part.iter().collect()).collect();
    parts.join(" ")
}

pub fn read(text: &str) -> Result<String> {
    let all = letters(text);
    let known = all.bytes().all(|byte| LETTERS.contains(&byte));
    ensure!(
        known && all.len() == LENGTH,
        say!("コードは英数字 16 桁です")
    );
    Ok(all)
}

fn sum(what: &[u8], text: &str) -> Key {
    let mut hash = Sha256::new();
    hash.update(b"malakt.link.v1/typed/");
    hash.update(what);
    hash.update(letters(text));
    hash.finalize().into()
}

pub fn secret(text: &str) -> Key {
    sum(b"psk/", text)
}

pub fn port(text: &str) -> u16 {
    let sum = sum(b"port/", text);
    PORTS.start() + u16::from_be_bytes([sum[0], sum[1]]) % PORTS.len() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_sixteen_letters_that_do_not_look_alike() {
        let text = fresh().unwrap();
        assert_eq!(text.len(), 19);
        assert!(!text.contains(['O', 'I', 'L', 'Z', 'S', 'B', 'U']));
        assert_eq!(spaced(&text), text);
        assert_ne!(fresh().unwrap(), text);
    }

    #[test]
    fn a_letter_that_looks_like_another_is_read_as_the_one_in_use() {
        let shown = "0112 58VA CDEF GHJK";
        let typed = "oilz-sbua cdefghjk";
        assert_eq!(read(typed).unwrap(), read(shown).unwrap());
        assert_eq!(spaced(typed), shown);
        assert_eq!(secret(typed), secret(shown));
        assert_eq!(port(typed), port(shown));
        assert_eq!(spaced("k7q2m9"), "K7Q2 M9");
        assert!(read("K7Q2").is_err());
    }

    #[test]
    fn a_code_uses_letters_from_the_whole_alphabet() {
        let drawn: String = (0..20).map(|_| fresh().unwrap()).collect();
        assert!(drawn.chars().any(|c| "DEFGHJKMNPQRTVWXY".contains(c)));
    }
}
