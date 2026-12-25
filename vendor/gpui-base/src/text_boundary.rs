use std::ops::Range;

use icu_segmenter::{WordSegmenter, options::WordBreakInvariantOptions};

#[derive(Clone, Copy)]
enum CharacterKind {
    Word,
    Whitespace,
    Newline,
    Other,
}

impl From<char> for CharacterKind {
    fn from(character: char) -> Self {
        if character == '_'
            || character.is_ascii_alphanumeric()
            || matches!(character, '\u{00C0}'..='\u{024F}' | '\u{0400}'..='\u{04FF}' | '\u{1E00}'..='\u{1EFF}' | '\u{0300}'..='\u{036F}')
        {
            Self::Word
        } else if matches!(character, '\n' | '\r') {
            Self::Newline
        } else if character.is_whitespace() {
            Self::Whitespace
        } else {
            Self::Other
        }
    }
}

pub(crate) fn word_range_from_chars(
    offset: usize,
    character: char,
    previous: impl Iterator<Item = char>,
    following: impl Iterator<Item = char>,
) -> Range<usize> {
    let kind = CharacterKind::from(character);
    let connects = |next| {
        matches!(
            (kind, CharacterKind::from(next)),
            (CharacterKind::Word, CharacterKind::Word)
                | (CharacterKind::Whitespace, CharacterKind::Whitespace)
        )
    };
    let start = previous
        .take(128)
        .take_while(|character| connects(*character))
        .fold(offset, |offset, character| offset - character.len_utf8());
    let end = following
        .take(128)
        .take_while(|character| connects(*character))
        .fold(offset + character.len_utf8(), |offset, character| {
            offset + character.len_utf8()
        });
    start..end
}

pub(crate) fn word_range_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let offset = clip_offset_left(text, offset);
    let character = text[offset..].chars().next()?;
    if let Some(range) = unspaced_word_range_at(text, offset) {
        return Some(range);
    }
    let end = offset + character.len_utf8();
    Some(word_range_from_chars(
        offset,
        character,
        text[..offset].chars().rev(),
        text[end..].chars(),
    ))
}

/// The word at `offset` when it is written in a script the character kinds
/// don't join, such as Japanese. `None` for every other character.
pub fn unspaced_word_range_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let offset = clip_offset_left(text, offset);
    let character = text[offset..].chars().next()?;
    if !is_unspaced_letter(character) {
        return None;
    }
    let line = line_range_at(text, offset);
    words(&text[line.clone()])
        .map(|word| line.start + word.start..line.start + word.end)
        .find(|word| word.contains(&offset))
}

pub(crate) fn is_unspaced_letter(character: char) -> bool {
    character.is_alphabetic() && matches!(CharacterKind::from(character), CharacterKind::Other)
}

/// The start of the last word in `line` that starts before `column`.
pub(crate) fn word_start_before(line: &str, column: usize) -> Option<usize> {
    words(line)
        .take_while(|word| word.start < column)
        .filter(|word| !line[word.clone()].trim().is_empty())
        .last()
        .map(|word| word.start)
}

/// The end of the first word in `line` that ends after `column`.
pub(crate) fn word_end_after(line: &str, column: usize) -> Option<usize> {
    words(line)
        .find(|word| word.end > column && !line[word.clone()].trim().is_empty())
        .map(|word| word.end)
}

fn words(line: &str) -> impl Iterator<Item = Range<usize>> {
    let mut start = 0;
    WordSegmenter::new_dictionary(WordBreakInvariantOptions::default())
        .segment_str(line)
        .filter(|end| *end > 0)
        .map(move |end| std::mem::replace(&mut start, end)..end)
}

pub(crate) fn line_range_at(text: &str, offset: usize) -> Range<usize> {
    let offset = clip_offset_left(text, offset);
    let start = text[..offset].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |newline| offset + newline);
    start..end
}

fn clip_offset_left(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "吾輩は猫である。";

    #[test]
    fn moving_back_stops_at_the_start_of_each_japanese_word() {
        let stops: Vec<_> = std::iter::successors(Some(TEXT.len()), |column| {
            word_start_before(TEXT, *column)
        })
        .collect();
        assert_eq!(stops, [24, 21, 15, 12, 9, 6, 0]);
    }

    #[test]
    fn moving_on_stops_at_the_end_of_each_japanese_word() {
        let stops: Vec<_> =
            std::iter::successors(Some(0), |column| word_end_after(TEXT, *column)).collect();
        assert_eq!(stops, [0, 6, 9, 12, 15, 21, 24]);
    }

    #[test]
    fn a_double_click_takes_the_whole_japanese_word() {
        let word = |offset| &TEXT[word_range_at(TEXT, offset).unwrap()];
        assert_eq!(word(0), "吾輩");
        assert_eq!(word(3), "吾輩");
        assert_eq!(word(6), "は");
        assert_eq!(word(18), "ある");
        assert_eq!(word(21), "。");
    }

    #[test]
    fn spaces_are_passed_over_together_with_the_word() {
        assert_eq!(word_start_before("q7xk  2mvp ", 11), Some(6));
        assert_eq!(word_start_before("q7xk  2mvp", 6), Some(0));
        assert_eq!(word_start_before("  q7xk", 2), None);
        assert_eq!(word_end_after("q7xk  2mvp", 3), Some(4));
        assert_eq!(word_end_after("q7xk  2mvp", 4), Some(10));
        assert_eq!(word_end_after("q7xk  ", 4), None);
    }
}
