//! Strips known Whisper silence-hallucinations from raw STT output.
//!
//! Whisper was trained on a huge pile of Russian subtitle boilerplate, so on
//! silence or near-silence it emits phantom captions — overwhelmingly
//! "Продолжение следует..." — either as the entire "transcript" (mic opened,
//! nothing said), tacked onto the end of a real dictation, or dropped between two
//! sentences where the speaker paused. Neither the LLM edit (told to keep every word verbatim) nor
//! `vocab::apply` removes them, so we cut them here, on the raw text, before
//! either pass runs.

/// Phrases Whisper invents on silence. Matched case-insensitively with any
/// trailing ellipsis / period / whitespace ignored. Keep entries lowercase and
/// without trailing dots.
const PHANTOMS: &[&str] = &[
    "продолжение следует",
];

/// Separators a phantom drags along (ellipsis, dots, whitespace).
const TAIL: &[char] = &['.', '…', ' ', '\t', '\n', '\r'];

/// Remove every phantom phrase. Returns "" if the text is nothing but one, and
/// the text unchanged when there is none.
///
/// At the end of the text the bare words are enough. In the middle (a pause
/// between two sentences) only the phrase with its ellipsis goes: Whisper always
/// writes the phantom that way, and a person may well say the words themselves.
pub fn strip(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut out = String::new();
    let mut found = false;
    let mut i = 0;
    while i < chars.len() {
        let Some(end) = phantom_end(&lower, i) else {
            out.push(chars[i]);
            i += 1;
            continue;
        };
        found = true;
        // Trim only whitespace: the real sentence's own period must survive.
        out.truncate(out.trim_end().len());
        if !out.is_empty() && end < chars.len() {
            out.push(' ');
        }
        i = end;
    }
    if found { out } else { text.to_string() }
}

/// Where the text goes on if a phantom starts at `i`: past its dots and spaces.
fn phantom_end(lower: &[char], i: usize) -> Option<usize> {
    if i > 0 && lower[i - 1].is_alphanumeric() {
        return None;
    }
    for p in PHANTOMS {
        let phrase: Vec<char> = p.chars().collect();
        if !lower[i..].starts_with(&phrase) {
            continue;
        }
        let rest = &lower[i + phrase.len()..];
        let tail = rest.iter().take_while(|c| TAIL.contains(c)).count();
        let ellipsis = rest.starts_with(&['…']) || rest.starts_with(&['.', '.']);
        if tail == rest.len() || ellipsis {
            return Some(i + phrase.len() + tail);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_text_is_phantom() {
        assert_eq!(strip("Продолжение следует..."), "");
        assert_eq!(strip("  продолжение следует  "), "");
        assert_eq!(strip("Продолжение следует…"), "");
    }

    #[test]
    fn trailing_phantom_after_real_text() {
        assert_eq!(
            strip("Давай начнём с аудита. Продолжение следует..."),
            "Давай начнём с аудита."
        );
        assert_eq!(
            strip("глянь что там с ribbit Продолжение следует..."),
            "глянь что там с ribbit"
        );
    }

    #[test]
    fn phantom_in_a_pause_between_sentences() {
        assert_eq!(
            strip(" чтобы начать туда писать.  Продолжение следует...  И буду писать."),
            " чтобы начать туда писать. И буду писать."
        );
        assert_eq!(strip("не хватает  Продолжение следует…  отзеркаливания"), "не хватает отзеркаливания");
        assert_eq!(strip("Продолжение следует... Поехали. Продолжение следует... Дальше."), "Поехали. Дальше.");
    }

    #[test]
    fn spoken_words_stay() {
        let said = "Вот это все продолжение следует. Этого писать не надо.";
        assert_eq!(strip(said), said);
        let other = "Не хватает продолжения следующего урока...";
        assert_eq!(strip(other), other);
    }

    #[test]
    fn leaves_clean_text_untouched() {
        assert_eq!(strip("Обычный текст без артефакта."), "Обычный текст без артефакта.");
        assert_eq!(strip(""), "");
    }
}
