//! One-time codes in notifications ("Your code is 482 913"). Worked out on
//! this PC only: a code needs a word that says it is one, and 4 to 8 digits
//! (spaces or a dash inside are allowed, as in "482 913" or "482-913").

const WORDS: [&str; 22] = [
    "code", "otp", "one-time", "one time", "verification", "verify", "passcode", "password", "pin",
    "2fa", "two-factor", "security", "sign-in", "sign in", "login", "log in", "authentication",
    "vérification", "connexion", "mot de passe", "código", "codice",
];

/// The code in a notification's text, digits only.
pub fn find_code(text: &str) -> Option<String> {
    let low = text.to_lowercase();
    if !WORDS.iter().any(|w| low.contains(w)) {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut best: Option<String> = None;
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // a run of digits with single spaces or dashes inside
        let start = i;
        let mut digits = String::new();
        let mut j = i;
        while j < chars.len() {
            let c = chars[j];
            if c.is_ascii_digit() {
                digits.push(c);
                j += 1;
            } else if (c == ' ' || c == '-') && j + 1 < chars.len() && chars[j + 1].is_ascii_digit() && !digits.is_empty() && digits.len() < 8 {
                j += 1;
            } else {
                break;
            }
        }
        let before = if start > 0 { chars[start - 1] } else { ' ' };
        let after = chars.get(j).copied().unwrap_or(' ');
        // not part of a word, an amount, a time or a phone number
        let fenced = |c: char| c.is_alphanumeric() || matches!(c, ':' | '.' | ',' | '/' | '+' | '€' | '$' | '£' | '%');
        if (4..=8).contains(&digits.len()) && !fenced(before) && !(fenced(after) && after != '.' && after != ',') {
            // trailing "." or "," ends a sentence; but "12.50" is an amount
            let next = chars.get(j + 1).copied().unwrap_or(' ');
            let amount = (after == '.' || after == ',') && next.is_ascii_digit();
            let year = digits.len() == 4 && (digits.starts_with("19") || digits.starts_with("20"));
            if !amount && !year && best.as_ref().map(|b| digits.len() > b.len()).unwrap_or(true) {
                best = Some(digits.clone());
            }
        }
        i = j.max(i + 1);
    }
    best.or_else(|| find_alnum_code(text))
}

/// Six-character codes with letters, like "K7M2QX" (Steam, Epic, some
/// banks): exactly six capital letters or digits, at least one of each kind.
fn find_alnum_code(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .find(|t| {
            t.len() == 6
                && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                && t.chars().any(|c| c.is_ascii_digit())
                && t.chars().any(|c| c.is_ascii_uppercase())
        })
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::find_code;

    #[test]
    fn codes() {
        assert_eq!(find_code("Your verification code is 482913").as_deref(), Some("482913"));
        assert_eq!(find_code("G-482913 is your Google verification code.").as_deref(), Some("482913"));
        assert_eq!(find_code("Votre code de connexion : 482 913").as_deref(), Some("482913"));
        assert_eq!(find_code("Use 7741 to sign in. Don't share it.").as_deref(), Some("7741"));
        assert_eq!(find_code("Code: 123-456").as_deref(), Some("123456"));
    }

    #[test]
    fn six_character_codes() {
        assert_eq!(find_code("Your Steam login code: K7M2QX").as_deref(), Some("K7M2QX"));
        assert_eq!(find_code("Use verification code 9F3A1B to sign in").as_deref(), Some("9F3A1B"));
        assert_eq!(find_code("Hello from the ACME team"), None);
    }

    #[test]
    fn not_codes() {
        assert_eq!(find_code("Meeting at 14:30 in room 4021"), None);
        assert_eq!(find_code("Your order 123456 has shipped"), None);
        assert_eq!(find_code("Promo code SUMMER, save 20% until 2026"), None);
        assert_eq!(find_code("Your code total is 1250.50 €"), None);
    }
}
