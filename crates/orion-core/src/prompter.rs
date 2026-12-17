//! Teleprompter that follows the voice. The script is cut into sentences;
//! what the speech recogniser hears is compared with the words of the
//! current sentence (and the next), and the prompter moves on once enough
//! of the sentence's key words have been said. No AI: plain word matching,
//! so it works offline, instantly, and is the same every time.

/// Lowercase letters and digits only, accents folded, so "Café," == "cafe".
fn norm(w: &str) -> String {
    w.chars()
        .filter_map(|c| {
            let c = c.to_lowercase().next()?;
            let c = match c {
                'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
                'ç' => 'c',
                'è' | 'é' | 'ê' | 'ë' => 'e',
                'ì' | 'í' | 'î' | 'ï' => 'i',
                'ñ' => 'n',
                'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
                'ù' | 'ú' | 'û' | 'ü' => 'u',
                'œ' => 'o',
                other => other,
            };
            c.is_alphanumeric().then_some(c)
        })
        .collect()
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || c == '-' || c == '\'' || c == '’').map(norm).filter(|w| !w.is_empty()).collect()
}

/// Cut a script into sentences at . ! ? … and at blank lines; each line
/// break inside a paragraph also ends a sentence (scripts are written that way).
pub fn sentences(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in script.lines() {
        let mut cur = String::new();
        let chars: Vec<char> = line.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            cur.push(c);
            let end = matches!(c, '.' | '!' | '?' | '…') && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
            if end {
                let t = cur.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                cur.clear();
            }
        }
        let t = cur.trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    out
}

pub struct Tracker {
    sentences: Vec<String>,
    /// Key words of each sentence (short filler words dropped).
    keys: Vec<Vec<String>>,
    cur: usize,
}

/// Share of a sentence's key words that must be heard to move on.
const NEED: f32 = 0.6;

impl Tracker {
    pub fn new(script: &str) -> Self {
        let sentences = sentences(script);
        let keys = sentences
            .iter()
            .map(|s| {
                let all = words(s);
                let long: Vec<String> = all.iter().filter(|w| w.chars().count() >= 4 || w.chars().any(|c| c.is_ascii_digit())).cloned().collect();
                if long.is_empty() { all } else { long }
            })
            .collect();
        Self { sentences, keys, cur: 0 }
    }

    pub fn sentences(&self) -> &[String] {
        &self.sentences
    }

    pub fn current(&self) -> usize {
        self.cur
    }

    pub fn is_done(&self) -> bool {
        self.cur >= self.sentences.len()
    }

    pub fn next(&mut self) {
        if self.cur < self.sentences.len() {
            self.cur += 1;
        }
    }

    pub fn prev(&mut self) {
        self.cur = self.cur.saturating_sub(1);
    }

    pub fn jump(&mut self, i: usize) {
        self.cur = i.min(self.sentences.len());
    }

    /// How much of sentence `i`'s key words appear in `heard` (0..=1).
    fn score(&self, i: usize, heard: &[String]) -> f32 {
        let keys = &self.keys[i];
        if keys.is_empty() {
            return 0.0;
        }
        let hit = keys.iter().filter(|k| heard.iter().any(|h| h == *k || (k.len() >= 6 && h.len() >= 6 && (k.starts_with(h.as_str()) || h.starts_with(k.as_str()))))).count();
        hit as f32 / keys.len() as f32
    }

    /// Feed what was just heard (the speech so far in the current phrase).
    /// Moves on when the current sentence is covered, or when the next one
    /// is (the reader skipped ahead). Returns true if it moved.
    pub fn hear(&mut self, text: &str) -> bool {
        if self.is_done() {
            return false;
        }
        let heard = words(text);
        if heard.is_empty() {
            return false;
        }
        let start = self.cur;
        // look ahead up to two sentences, the furthest covered one wins
        for ahead in (0..=2).rev() {
            let i = self.cur + ahead;
            if i < self.sentences.len() && self.score(i, &heard) >= NEED {
                self.cur = i + 1;
                break;
            }
        }
        self.cur != start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "Hello and welcome to the channel. Today we look at a small tool for Windows!\nIt replaces the taskbar. Is that useful? Let's find out.";

    #[test]
    fn splits_sentences() {
        let s = sentences(SCRIPT);
        assert_eq!(s.len(), 5);
        assert_eq!(s[1], "Today we look at a small tool for Windows!");
        assert_eq!(s[4], "Let's find out.");
    }

    #[test]
    fn follows_the_voice() {
        let mut t = Tracker::new(SCRIPT);
        assert!(!t.hear("hello and"));
        assert!(t.hear("hello and welcome to the channel"));
        assert_eq!(t.current(), 1);
        assert!(t.hear("today we look at a small tool for windows"));
        assert_eq!(t.current(), 2);
    }

    #[test]
    fn skipping_ahead_is_followed() {
        let mut t = Tracker::new(SCRIPT);
        t.hear("hello and welcome to the channel");
        // the reader skips a sentence
        assert!(t.hear("it replaces the taskbar"));
        assert_eq!(t.current(), 3);
    }

    #[test]
    fn accents_and_punctuation_do_not_matter() {
        let mut t = Tracker::new("Voilà un café très chaud.");
        assert!(t.hear("voila un cafe tres chaud"));
        assert!(t.is_done());
    }

    #[test]
    fn manual_moves_stay_in_range() {
        let mut t = Tracker::new("One. Two.");
        t.prev();
        assert_eq!(t.current(), 0);
        t.next();
        t.next();
        t.next();
        assert!(t.is_done());
        t.jump(99);
        assert_eq!(t.current(), 2);
    }

    #[test]
    fn unrelated_speech_does_nothing() {
        let mut t = Tracker::new(SCRIPT);
        assert!(!t.hear("what time is it right now"));
        assert_eq!(t.current(), 0);
    }
}
