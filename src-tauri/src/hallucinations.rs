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

/// Polite endings Whisper also invents on a silent tail. Unlike `PHANTOMS`, people
/// do say these, so the words alone prove nothing: they go only when the recording
/// holds no voice at that spot. Lowercase, longest first.
const THANKS: &[&str] = &[
    "спасибо за внимание",
    "спасибо за просмотр",
    "thanks for watching",
    "thank you for watching",
    "спасибо",
    "thank you",
];

/// Less voice than this (seconds) is a click or a breath, not a word.
const MIN_VOICE_SECS: f32 = 0.15;

/// Cut a trailing "Спасибо." that nobody said. `words` are the recogniser's words
/// as (text, start, end) in seconds; without them the text is returned unchanged.
pub fn strip_unspoken_thanks(text: &str, words: &[(String, f32, f32)], samples: &[f32], rate: u32) -> String {
    let bare = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    for phrase in THANKS {
        let want: Vec<&str> = phrase.split(' ').collect();
        let Some(at) = words.len().checked_sub(want.len()) else { continue };
        if !words[at..].iter().zip(&want).all(|(w, p)| bare(&w.0) == *p) {
            continue;
        }
        // The recogniser stretches invented words over the silence, so look at
        // everything after the last real word, not at the word's own times.
        let from = if at == 0 { 0.0 } else { words[at - 1].2 };
        if voice_secs(samples, rate, from) >= MIN_VOICE_SECS {
            return text.to_string();
        }
        let mut out = text;
        for p in want.iter().rev() {
            out = out.trim_end_matches(|c: char| !c.is_alphanumeric());
            let Some((start, _)) = out.char_indices().rev().nth(p.chars().count() - 1) else { return text.to_string() };
            if out[start..].to_lowercase() != *p {
                return text.to_string();
            }
            out = &out[..start];
        }
        return out.trim_end().to_string();
    }
    text.to_string()
}

/// Seconds of voice after `from`: 20 ms frames well above the recording's own
/// background and not far below its speech level.
fn voice_secs(samples: &[f32], rate: u32, from: f32) -> f32 {
    let len = (rate / 50).max(1) as usize;
    let level: Vec<f32> = samples
        .chunks(len)
        .map(|f| (f.iter().map(|x| x * x).sum::<f32>() / f.len() as f32).sqrt())
        .collect();
    if level.is_empty() {
        return 0.0;
    }
    let mut sorted = level.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = (sorted[sorted.len() / 10] * 3.0).max(sorted[sorted.len() * 9 / 10] * 0.15);
    let first = (from * 50.0) as usize;
    level.iter().skip(first).filter(|l| **l > floor).count() as f32 / 50.0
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

    /// `parts`: (seconds, loud?) — a voice-like tone or room noise.
    fn sound(parts: &[(f32, bool)]) -> Vec<f32> {
        let mut out = Vec::new();
        for (secs, loud) in parts {
            for i in 0..(secs * 16000.0) as usize {
                let a = if *loud { 0.2 } else { 0.002 };
                out.push(a * (i as f32 * 0.3).sin());
            }
        }
        out
    }

    fn words(list: &[(&str, f32, f32)]) -> Vec<(String, f32, f32)> {
        list.iter().map(|(w, a, b)| (w.to_string(), *a, *b)).collect()
    }

    #[test]
    fn thanks_on_a_silent_tail_goes() {
        let w = words(&[("ему", 0.5, 1.0), ("написать.", 1.0, 2.0), ("Спасибо.", 2.0, 3.9)]);
        let audio = sound(&[(2.0, true), (2.0, false)]);
        assert_eq!(strip_unspoken_thanks("ему написать. Спасибо.", &w, &audio, 16000), "ему написать.");
        let w = words(&[("ok", 0.0, 2.0), ("Thank", 2.0, 3.0), ("you.", 3.0, 3.9)]);
        assert_eq!(strip_unspoken_thanks("ok Thank you.", &w, &audio, 16000), "ok");
    }

    #[test]
    fn thanks_as_the_whole_silent_recording_goes() {
        let w = words(&[("Спасибо.", 0.0, 2.5)]);
        assert_eq!(strip_unspoken_thanks(" Спасибо.", &w, &sound(&[(2.0, false)]), 16000), "");
    }

    #[test]
    fn spoken_thanks_stays() {
        let w = words(&[("написать.", 0.0, 2.0), ("Спасибо.", 2.0, 3.0)]);
        let audio = sound(&[(2.0, true), (0.5, false), (0.5, true), (0.5, false)]);
        assert_eq!(strip_unspoken_thanks("написать. Спасибо.", &w, &audio, 16000), "написать. Спасибо.");
    }

    #[test]
    fn thanks_without_word_times_stays() {
        let audio = sound(&[(2.0, true), (2.0, false)]);
        assert_eq!(strip_unspoken_thanks("написать. Спасибо.", &[], &audio, 16000), "написать. Спасибо.");
    }

    #[test]
    fn other_last_words_stay() {
        let w = words(&[("скажи", 0.0, 1.0), ("спасибо", 1.0, 1.5), ("ему", 1.5, 2.0)]);
        let audio = sound(&[(2.0, true), (2.0, false)]);
        assert_eq!(strip_unspoken_thanks("скажи спасибо ему", &w, &audio, 16000), "скажи спасибо ему");
    }
}
