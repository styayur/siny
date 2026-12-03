//! Language-aware number reading for the shared Kokoro engine.
//!
//! sherpa-onnx applies the Chinese date, number, and phone rule FSTs to every
//! request. Digits in English text were therefore spoken in Mandarin. This
//! module rewrites only English-context numbers into English words before those
//! FSTs run. Chinese-context digits are copied unchanged so the existing
//! Mandarin readings stay intact.

use crate::tts::KOKORO_VOICES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingLanguage {
    English,
    Chinese,
    Unspecified,
}

/// Routing decision for one numeric token. Exposed for fixtures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberRoute {
    pub language: ReadingLanguage,
    pub original: String,
    pub spoken: String,
}

pub fn voice_language(voice_id: i32) -> ReadingLanguage {
    let Some(name) = voice_id
        .try_into()
        .ok()
        .and_then(|id: usize| KOKORO_VOICES.get(id))
        .copied()
    else {
        return ReadingLanguage::Unspecified;
    };
    match name.as_bytes().first().copied() {
        Some(b'z') => ReadingLanguage::Chinese,
        Some(b'a' | b'b') => ReadingLanguage::English,
        _ => ReadingLanguage::Unspecified,
    }
}

/// Rewrite English-context numbers so the global Chinese rule FSTs cannot match them.
pub fn prepare(text: &str, voice_id: i32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let voice = voice_language(voice_id);
    let mut context = LanguageContext::default();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if let Some((end, spoken)) = rewrite_at(&chars, i, voice, &mut context) {
            if let (Some(prev), Some(next)) = (out.chars().last(), spoken.chars().next()) {
                if is_cjk(prev) && next.is_ascii_alphabetic() {
                    out.push(' ');
                }
            }
            out.push_str(&spoken);
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub fn routes(text: &str, voice_id: i32) -> Vec<NumberRoute> {
    let chars: Vec<char> = text.chars().collect();
    let voice = voice_language(voice_id);
    let mut context = LanguageContext::default();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some((end, route)) = route_at(&chars, i, voice, &mut context) {
            found.push(route);
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

fn rewrite_at(
    chars: &[char],
    i: usize,
    voice: ReadingLanguage,
    context: &mut LanguageContext,
) -> Option<(usize, String)> {
    route_at(chars, i, voice, context).map(|(end, route)| (end, route.spoken))
}

fn route_at(
    chars: &[char],
    i: usize,
    voice: ReadingLanguage,
    context: &mut LanguageContext,
) -> Option<(usize, NumberRoute)> {
    let token = parse_token(chars, i)?;
    let language = context.language(chars, token.start, token.end, voice);
    let original: String = chars[token.start..token.end].iter().collect();
    let spoken = match language {
        ReadingLanguage::English => speak_english(&token, chars),
        ReadingLanguage::Chinese | ReadingLanguage::Unspecified => original.clone(),
    };
    Some((
        token.end,
        NumberRoute {
            language,
            original,
            spoken,
        },
    ))
}

#[derive(Clone)]
struct Token {
    start: usize,
    end: usize,
    kind: TokenKind,
}

#[derive(Clone)]
enum TokenKind {
    Cardinal {
        negative: bool,
        value: u64,
        leading_zeros: bool,
        digit_count: usize,
    },
    Decimal {
        negative: bool,
        whole: String,
        fraction: String,
    },
    Version {
        parts: Vec<String>,
    },
    Digits {
        negative: bool,
        digits: String,
    },
    Date {
        month: u32,
        day: u32,
        year: u32,
    },
    InvalidDate,
    Percent {
        inner: Box<TokenKind>,
    },
    Unit {
        inner: Box<TokenKind>,
        unit: &'static str,
    },
}

fn parse_token(chars: &[char], i: usize) -> Option<Token> {
    if !is_number_start(chars, i) {
        return None;
    }
    if let Some(token) = parse_month_name_date(chars, i) {
        return Some(token);
    }
    let (sign_end, negative) = parse_sign(chars, i);
    if !is_digit(chars.get(sign_end).copied().unwrap_or(' ')) {
        return None;
    }
    if let Some(token) = parse_numeric_date(chars, i, sign_end, negative) {
        return Some(token);
    }
    let number = parse_number_body(chars, sign_end)?;
    let mut token = Token {
        start: i,
        end: number.end,
        kind: number.kind.kind(negative),
    };
    if let Some((end, unit)) = parse_unit(chars, token.end) {
        token.kind = TokenKind::Unit {
            inner: Box::new(token.kind),
            unit,
        };
        token.end = end;
    } else if at_percent(chars, token.end) {
        token.kind = TokenKind::Percent {
            inner: Box::new(token.kind),
        };
        token.end = skip_space(chars, token.end) + 1;
    }
    Some(token)
}

struct NumberBody {
    end: usize,
    kind: NumberBodyKind,
}

enum NumberBodyKind {
    Cardinal {
        value: u64,
        leading_zeros: bool,
        digit_count: usize,
    },
    Decimal {
        whole: String,
        fraction: String,
    },
    Version {
        parts: Vec<String>,
    },
    Digits {
        digits: String,
    },
}

impl NumberBodyKind {
    fn kind(self, negative: bool) -> TokenKind {
        match self {
            Self::Cardinal {
                value,
                leading_zeros,
                digit_count,
            } => TokenKind::Cardinal {
                negative,
                value,
                leading_zeros,
                digit_count,
            },
            Self::Decimal { whole, fraction } => TokenKind::Decimal {
                negative,
                whole,
                fraction,
            },
            Self::Version { parts } => TokenKind::Version { parts },
            Self::Digits { digits } => TokenKind::Digits { negative, digits },
        }
    }
}

fn parse_number_body(chars: &[char], start: usize) -> Option<NumberBody> {
    let (raw_end, raw) = read_grouped_digits(chars, start)?;
    if chars.get(raw_end) == Some(&'.') && chars.get(raw_end + 1).is_some_and(|c| is_digit(*c)) {
        let mut parts = vec![strip_commas(&raw)];
        let mut cursor = raw_end;
        while chars.get(cursor) == Some(&'.') && chars.get(cursor + 1).is_some_and(|c| is_digit(*c))
        {
            let (part_end, part) = read_plain_digits(chars, cursor + 1)?;
            parts.push(part);
            cursor = part_end;
        }
        let kind = if parts.len() == 2 {
            NumberBodyKind::Decimal {
                whole: parts[0].clone(),
                fraction: parts[1].clone(),
            }
        } else {
            NumberBodyKind::Version { parts }
        };
        return Some(NumberBody { end: cursor, kind });
    }
    let digits = strip_commas(&raw);
    if digits.len() >= 7 && !raw.contains(',') {
        return Some(NumberBody {
            end: raw_end,
            kind: NumberBodyKind::Digits { digits },
        });
    }
    let value = digits.parse::<u64>().ok()?;
    Some(NumberBody {
        end: raw_end,
        kind: NumberBodyKind::Cardinal {
            value,
            leading_zeros: digits.len() > 1 && digits.starts_with('0'),
            digit_count: digits.len(),
        },
    })
}

fn parse_numeric_date(
    chars: &[char],
    start: usize,
    digit_at: usize,
    negative: bool,
) -> Option<Token> {
    if negative {
        return None;
    }
    let (year_end, year_text) = read_plain_digits(chars, digit_at)?;
    if year_text.len() == 4 {
        let sep = chars.get(year_end).copied()?;
        if matches!(sep, '-' | '/' | '.') {
            let (month_end, month_text) = read_plain_digits(chars, year_end + 1)?;
            let sep2 = chars.get(month_end).copied()?;
            if sep2 == sep {
                let (day_end, day_text) = read_plain_digits(chars, month_end + 1)?;
                if (1..=2).contains(&month_text.len()) && (1..=2).contains(&day_text.len()) {
                    return Some(date_token(
                        start,
                        day_end,
                        &year_text,
                        &month_text,
                        &day_text,
                    ));
                }
            }
        }
    }
    let (first_end, first) = read_plain_digits(chars, digit_at)?;
    if chars.get(first_end) == Some(&'/') && (1..=2).contains(&first.len()) {
        let (second_end, second) = read_plain_digits(chars, first_end + 1)?;
        if chars.get(second_end) == Some(&'/') && (1..=2).contains(&second.len()) {
            let (year_end, year) = read_plain_digits(chars, second_end + 1)?;
            if year.len() == 4 {
                let first_n = first.parse::<u32>().ok()?;
                let second_n = second.parse::<u32>().ok()?;
                let (month, day) = if first_n > 12 {
                    (second_n, first_n)
                } else {
                    (first_n, second_n)
                };
                return Some(date_token_parts(
                    start,
                    year_end,
                    month,
                    day,
                    year.parse().ok()?,
                ));
            }
        }
    }
    None
}

fn date_token(start: usize, end: usize, year: &str, month: &str, day: &str) -> Token {
    date_token_parts(
        start,
        end,
        month.parse().unwrap_or(0),
        day.parse().unwrap_or(0),
        year.parse().unwrap_or(0),
    )
}

fn date_token_parts(start: usize, end: usize, month: u32, day: u32, year: u32) -> Token {
    let valid = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (1000..=9999).contains(&year)
        && day <= days_in_month(month, year);
    Token {
        start,
        end,
        kind: if valid {
            TokenKind::Date { month, day, year }
        } else {
            TokenKind::InvalidDate
        },
    }
}

fn parse_month_name_date(chars: &[char], i: usize) -> Option<Token> {
    let (name_end, month) = month_name_at(chars, i)?;
    let day_at = skip_space(chars, name_end);
    let (day_end, day_text) = read_plain_digits(chars, day_at)?;
    if !(1..=2).contains(&day_text.len()) {
        return None;
    }
    let mut year_at = skip_space(chars, day_end);
    if chars.get(year_at) == Some(&',') {
        year_at = skip_space(chars, year_at + 1);
    }
    let (year_end, year_text) = read_plain_digits(chars, year_at)?;
    if year_text.len() != 4 {
        return None;
    }
    Some(date_token_parts(
        i,
        year_end,
        month,
        day_text.parse().ok()?,
        year_text.parse().ok()?,
    ))
}

fn parse_sign(chars: &[char], i: usize) -> (usize, bool) {
    if matches!(chars.get(i).copied(), Some('-' | '−' | '－'))
        && !prev_is_value(chars, i)
        && chars.get(i + 1).is_some_and(|c| is_digit(*c))
    {
        (i + 1, true)
    } else {
        (i, false)
    }
}

fn parse_unit(chars: &[char], end: usize) -> Option<(usize, &'static str)> {
    let attached = end;
    let spaced = skip_space(chars, end);
    for (at, allow_space) in [(attached, false), (spaced, true)] {
        if allow_space && at == end {
            continue;
        }
        if let Some((unit_end, unit)) = unit_at(chars, at, allow_space) {
            return Some((unit_end, unit));
        }
    }
    None
}

fn unit_at(chars: &[char], at: usize, spaced: bool) -> Option<(usize, &'static str)> {
    if at >= chars.len() {
        return None;
    }
    if matches!(chars[at], '℃' | '℉') {
        return Some((
            at + 1,
            if chars[at] == '℃' {
                "degrees Celsius"
            } else {
                "degrees Fahrenheit"
            },
        ));
    }
    let mut cursor = at;
    if matches!(chars[cursor], '°' | 'º') {
        cursor += 1;
        cursor = skip_space(chars, cursor);
        let (letter_end, letters) = read_ascii_letters(chars, cursor)?;
        let unit = match letters.to_ascii_lowercase().as_str() {
            "c" => "degrees Celsius",
            "f" => "degrees Fahrenheit",
            _ => return None,
        };
        return Some((letter_end, unit));
    }
    let (letter_end, letters) = read_ascii_letters(chars, at)?;
    let lower = letters.to_ascii_lowercase();
    let (unit, consumed) = match lower.as_str() {
        "km" => ("kilometers", letter_end),
        "cm" => ("centimeters", letter_end),
        "mm" => ("millimeters", letter_end),
        "kg" => ("kilograms", letter_end),
        "mg" => ("milligrams", letter_end),
        "lb" | "lbs" => ("pounds", letter_end),
        "oz" => ("ounces", letter_end),
        "mi" => ("miles", letter_end),
        "ft" => ("feet", letter_end),
        "ms" => ("milliseconds", letter_end),
        "hz" => ("hertz", letter_end),
        "khz" => ("kilohertz", letter_end),
        "mhz" => ("megahertz", letter_end),
        "kb" => ("kilobytes", letter_end),
        "mb" => ("megabytes", letter_end),
        "gb" => ("gigabytes", letter_end),
        "tb" => ("terabytes", letter_end),
        "mph" => ("miles per hour", letter_end),
        "m" if !spaced => ("meters", letter_end),
        "g" if !spaced => ("grams", letter_end),
        "s" if !spaced => ("seconds", letter_end),
        "in" if !spaced => ("inches", letter_end),
        _ => {
            if lower == "km" {
                ("kilometers", letter_end)
            } else {
                return None;
            }
        }
    };
    let mut end = consumed;
    if chars.get(end) == Some(&'/') {
        let rate = read_ascii_letters(chars, end + 1)
            .map(|(rate_end, rate)| (rate_end, rate.to_ascii_lowercase()));
        if let Some((rate_end, rate)) = rate {
            let spoken = match (unit, rate.as_str()) {
                ("kilometers", "h") => "kilometers per hour",
                ("meters", "s") => "meters per second",
                _ => return Some((consumed, unit)),
            };
            end = rate_end;
            return Some((end, spoken));
        }
    }
    Some((end, unit))
}

/// Tokens are visited in source order, so each context cursor only moves forward.
/// Inspect original characters, including letters in earlier dates and units.
#[derive(Default)]
struct LanguageContext {
    scanned_until: usize,
    left: Option<char>,
    right_at: usize,
}

impl LanguageContext {
    fn language(
        &mut self,
        chars: &[char],
        start: usize,
        end: usize,
        voice: ReadingLanguage,
    ) -> ReadingLanguage {
        for &ch in &chars[self.scanned_until..start] {
            if is_latin(ch) || is_cjk(ch) {
                self.left = Some(ch);
            }
        }
        self.scanned_until = start;
        self.right_at = self.right_at.max(end);
        while self.right_at < chars.len()
            && !is_latin(chars[self.right_at])
            && !is_cjk(chars[self.right_at])
        {
            self.right_at += 1;
        }
        let right = chars.get(self.right_at).copied();
        if immediate_ordinal_prefix(chars, start) || right.is_some_and(is_cjk) {
            return ReadingLanguage::Chinese;
        }
        match (self.left, right) {
            (_, Some(right)) if is_latin(right) => ReadingLanguage::English,
            (Some(left), _) if is_latin(left) => ReadingLanguage::English,
            (Some(left), _) if is_cjk(left) => ReadingLanguage::Chinese,
            (None, Some(right)) if is_cjk(right) => ReadingLanguage::Chinese,
            _ => voice,
        }
    }
}

fn speak_english(token: &Token, chars: &[char]) -> String {
    match &token.kind {
        TokenKind::Date { month, day, year } => format!(
            "{} {}, {}",
            month_name(*month),
            ordinal(*day),
            year_words(*year)
        ),
        TokenKind::InvalidDate => chars[token.start..token.end].iter().collect(),
        TokenKind::Cardinal {
            negative,
            value,
            leading_zeros,
            digit_count,
        } => {
            let body = if *leading_zeros || (*digit_count >= 7 && *value > 0) {
                digit_words(&value.to_string())
            } else if year_context(chars, token.start) && is_year_value(*value, *digit_count) {
                year_words(*value as u32)
            } else {
                cardinal(*value)
            };
            signed(*negative, body)
        }
        TokenKind::Percent { inner } => format!("{} percent", speak_kind(inner)),
        TokenKind::Unit { inner, unit } => format!("{} {unit}", speak_kind(inner)),
        other => speak_kind(other),
    }
}

fn year_context(chars: &[char], start: usize) -> bool {
    matches!(
        previous_word(chars, start).as_deref(),
        Some(
            "in" | "year"
                | "since"
                | "during"
                | "from"
                | "until"
                | "till"
                | "by"
                | "circa"
                | "around"
                | "before"
                | "after"
                | "between"
                | "copyright"
        )
    )
}

fn previous_word(chars: &[char], start: usize) -> Option<String> {
    let mut end = start;
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    if end == 0 || !chars[end - 1].is_ascii_alphabetic() {
        return None;
    }
    let mut begin = end;
    while begin > 0 && chars[begin - 1].is_ascii_alphabetic() {
        begin -= 1;
    }
    Some(
        chars[begin..end]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase(),
    )
}

fn speak_kind(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Cardinal {
            negative,
            value,
            leading_zeros,
            digit_count,
        } => {
            let body = if *leading_zeros || (*digit_count >= 7 && *value > 0) {
                digit_words(&value.to_string())
            } else {
                cardinal(*value)
            };
            signed(*negative, body)
        }
        TokenKind::Decimal {
            negative,
            whole,
            fraction,
        } => {
            let whole_words = if whole.starts_with('0') && whole.len() > 1 {
                digit_words(whole)
            } else {
                cardinal(whole.parse().unwrap_or(0))
            };
            signed(
                *negative,
                format!("{whole_words} point {}", digit_words(fraction)),
            )
        }
        TokenKind::Version { parts } => parts
            .iter()
            .map(|part| cardinal(part.parse().unwrap_or(0)))
            .collect::<Vec<_>>()
            .join(" point "),
        TokenKind::Digits { negative, digits } => signed(*negative, digit_words(digits)),
        TokenKind::Date { .. }
        | TokenKind::InvalidDate
        | TokenKind::Percent { .. }
        | TokenKind::Unit { .. } => String::new(),
    }
}

fn signed(negative: bool, body: String) -> String {
    if negative {
        format!("minus {body}")
    } else {
        body
    }
}

fn is_year_value(value: u64, digits: usize) -> bool {
    digits == 4 && (1000..10000).contains(&value)
}

fn cardinal(n: u64) -> String {
    if n < 20 {
        return ONES[n as usize].to_string();
    }
    if n < 100 {
        let tens = TENS[(n / 10) as usize];
        let ones = n % 10;
        return if ones == 0 {
            tens.to_string()
        } else {
            format!("{tens}-{}", ONES[ones as usize])
        };
    }
    if n < 1000 {
        let hundreds = n / 100;
        let rest = n % 100;
        return if rest == 0 {
            format!("{} hundred", ONES[hundreds as usize])
        } else {
            format!("{} hundred {}", ONES[hundreds as usize], cardinal(rest))
        };
    }
    for (scale, name) in [
        (1_000_000_000_000, "trillion"),
        (1_000_000_000, "billion"),
        (1_000_000, "million"),
        (1_000, "thousand"),
    ] {
        if n >= scale {
            let high = n / scale;
            let rest = n % scale;
            return if rest == 0 {
                format!("{} {name}", cardinal(high))
            } else {
                format!("{} {name} {}", cardinal(high), cardinal(rest))
            };
        }
    }
    digit_words(&n.to_string())
}

fn year_words(year: u32) -> String {
    if !(1000..10000).contains(&year) {
        return cardinal(year as u64);
    }
    if year.is_multiple_of(1000) {
        return cardinal(year as u64);
    }
    if (2000..2010).contains(&year) {
        let rest = year - 2000;
        return if rest == 0 {
            "two thousand".to_string()
        } else {
            format!("two thousand {}", cardinal(rest as u64))
        };
    }
    let high = year / 100;
    let low = year % 100;
    if low == 0 {
        format!("{} hundred", cardinal(high as u64))
    } else {
        format!("{} {}", cardinal(high as u64), cardinal(low as u64))
    }
}

fn ordinal(n: u32) -> String {
    const SMALL: [&str; 20] = [
        "zeroth",
        "first",
        "second",
        "third",
        "fourth",
        "fifth",
        "sixth",
        "seventh",
        "eighth",
        "ninth",
        "tenth",
        "eleventh",
        "twelfth",
        "thirteenth",
        "fourteenth",
        "fifteenth",
        "sixteenth",
        "seventeenth",
        "eighteenth",
        "nineteenth",
    ];
    if n < 20 {
        return SMALL[n as usize].to_string();
    }
    let tens = TENS[(n / 10) as usize];
    let ones = n % 10;
    if ones == 0 {
        return format!("{tens}th");
    }
    format!("{tens}-{}", SMALL[ones as usize])
}

fn digit_words(digits: &str) -> String {
    digits
        .chars()
        .filter_map(digit_word)
        .collect::<Vec<_>>()
        .join(" ")
}

fn digit_word(c: char) -> Option<&'static str> {
    Some(match c {
        '0' => "zero",
        '1' => "one",
        '2' => "two",
        '3' => "three",
        '4' => "four",
        '5' => "five",
        '6' => "six",
        '7' => "seven",
        '8' => "eight",
        '9' => "nine",
        _ => return None,
    })
}

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn month_name(month: u32) -> &'static str {
    MONTHS
        .get(month.wrapping_sub(1) as usize)
        .copied()
        .unwrap_or("unknown")
}

fn days_in_month(month: u32, year: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if year.is_multiple_of(400) || (year.is_multiple_of(4) && !year.is_multiple_of(100)) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn month_name_at(chars: &[char], i: usize) -> Option<(usize, u32)> {
    // September is the longest accepted name. Reject longer words without
    // scanning and allocating their entire suffix at every character.
    let mut word = [0u8; 9];
    let mut end = i;
    while let Some(ch) = chars.get(end).filter(|ch| ch.is_ascii_alphabetic()) {
        if end - i == word.len() {
            return None;
        }
        word[end - i] = ch.to_ascii_lowercase() as u8;
        end += 1;
    }
    let month = match &word[..end - i] {
        b"january" | b"jan" => 1,
        b"february" | b"feb" => 2,
        b"march" | b"mar" => 3,
        b"april" | b"apr" => 4,
        b"may" => 5,
        b"june" | b"jun" => 6,
        b"july" | b"jul" => 7,
        b"august" | b"aug" => 8,
        b"september" | b"sep" | b"sept" => 9,
        b"october" | b"oct" => 10,
        b"november" | b"nov" => 11,
        b"december" | b"dec" => 12,
        _ => return None,
    };
    Some((end, month))
}

fn is_number_start(chars: &[char], i: usize) -> bool {
    let Some(ch) = chars.get(i).copied() else {
        return false;
    };
    if is_digit(ch) || month_name_at(chars, i).is_some() {
        return true;
    }
    matches!(ch, '-' | '−' | '－')
        && !prev_is_value(chars, i)
        && chars.get(i + 1).is_some_and(|c| is_digit(*c))
}

fn prev_is_value(chars: &[char], i: usize) -> bool {
    i > 0 && (is_digit(chars[i - 1]) || is_latin(chars[i - 1]))
}

fn immediate_ordinal_prefix(chars: &[char], start: usize) -> bool {
    start > 0 && chars[start - 1] == '第'
}

fn read_grouped_digits(chars: &[char], start: usize) -> Option<(usize, String)> {
    let (end, first) = read_plain_digits(chars, start)?;
    if first.len() > 3 || chars.get(end) != Some(&',') {
        return Some((end, first));
    }
    let mut raw = first;
    let mut cursor = end;
    while chars.get(cursor) == Some(&',') {
        let (group_end, group) = read_plain_digits(chars, cursor + 1)?;
        if group.len() != 3 {
            break;
        }
        raw.push(',');
        raw.push_str(&group);
        cursor = group_end;
    }
    Some((cursor, raw))
}

fn read_plain_digits(chars: &[char], start: usize) -> Option<(usize, String)> {
    let mut end = start;
    let mut out = String::new();
    while end < chars.len() && is_digit(chars[end]) {
        out.push(ascii_digit(chars[end])?);
        end += 1;
    }
    if out.is_empty() {
        None
    } else {
        Some((end, out))
    }
}

fn read_ascii_letters(chars: &[char], start: usize) -> Option<(usize, String)> {
    let mut end = start;
    let mut out = String::new();
    while end < chars.len() && chars[end].is_ascii_alphabetic() {
        out.push(chars[end]);
        end += 1;
    }
    if out.is_empty() {
        None
    } else {
        Some((end, out))
    }
}

fn skip_space(chars: &[char], mut i: usize) -> usize {
    while chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    i
}

fn at_percent(chars: &[char], end: usize) -> bool {
    let at = skip_space(chars, end);
    matches!(chars.get(at).copied(), Some('%' | '％'))
}

fn strip_commas(value: &str) -> String {
    value.chars().filter(|c| *c != ',').collect()
}

fn is_digit(ch: char) -> bool {
    ch.is_ascii_digit() || ('０'..='９').contains(&ch)
}

fn ascii_digit(ch: char) -> Option<char> {
    if ch.is_ascii_digit() {
        Some(ch)
    } else if ('０'..='９').contains(&ch) {
        Some(char::from_u32(
            u32::from('0') + (u32::from(ch) - u32::from('０')),
        )?)
    } else {
        None
    }
}

fn is_latin(ch: char) -> bool {
    ch.is_ascii_alphabetic()
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH_VOICE: i32 = 3;
    const CHINESE_VOICE: i32 = 45;

    fn spoken(text: &str) -> String {
        prepare(text, ENGLISH_VOICE)
    }

    #[test]
    fn english_integers_decimals_negatives_and_units() {
        assert_eq!(spoken("I have 3 cats"), "I have three cats");
        assert_eq!(spoken("pi is 3.14"), "pi is three point one four");
        assert_eq!(spoken("the value is -12"), "the value is minus twelve");
        assert_eq!(spoken("a 50% increase"), "a fifty percent increase");
        assert_eq!(spoken("walk 5 km"), "walk five kilometers");
        assert_eq!(spoken("use 10 MB"), "use ten megabytes");
        assert_eq!(
            spoken("it is -3.5°C"),
            "it is minus three point five degrees Celsius"
        );
    }

    #[test]
    fn english_dates_and_years_keep_cardinals_separate() {
        assert_eq!(
            spoken("on 2024-01-02"),
            "on January second, twenty twenty-four"
        );
        assert_eq!(spoken("in 1996"), "in nineteen ninety-six");
        assert_eq!(
            spoken("January 2, 2024 arrived"),
            "January second, twenty twenty-four arrived"
        );
        assert_eq!(
            spoken("Room 2024 is open"),
            "Room two thousand twenty-four is open"
        );
        assert_eq!(
            spoken("on 13/02/2024"),
            "on February thirteenth, twenty twenty-four"
        );
        assert_eq!(spoken("since 1999"), "since nineteen ninety-nine");
        assert_eq!(
            spoken("the year 2012 ended"),
            "the year twenty twelve ended"
        );
    }

    #[test]
    fn invalid_dates_keep_their_original_text() {
        assert_eq!(spoken("on 2024-13-40"), "on 2024-13-40");
        assert_eq!(spoken("meet 2024-02-31 later"), "meet 2024-02-31 later");
        assert_eq!(spoken("use 13/40/2024"), "use 13/40/2024");
    }

    #[test]
    fn chinese_context_and_mixed_text_follow_the_documented_split() {
        assert_eq!(spoken("我有3个苹果"), "我有3个苹果");
        assert_eq!(
            spoken("I have 3 cats和5个苹果"),
            "I have three cats和5个苹果"
        );
        assert_eq!(spoken("第3 chapter"), "第3 chapter");
        assert_eq!(spoken("价格3 dollars"), "价格 three dollars");
        let isolated = routes("3", CHINESE_VOICE);
        assert_eq!(isolated[0].language, ReadingLanguage::Chinese);
        assert_eq!(isolated[0].spoken, "3");
        assert_eq!(prepare("3", ENGLISH_VOICE), "three");
    }

    #[test]
    fn long_digit_runs_are_not_read_as_huge_cardinals() {
        assert_eq!(
            spoken("call 5551212 now"),
            "call five five five one two one two now"
        );
    }

    #[test]
    fn context_cursors_include_consumed_tokens_and_distant_language() {
        let numbers = "3 ".repeat(10_000);
        assert_eq!(spoken(&numbers), "three ".repeat(10_000));
        assert_eq!(prepare(&numbers, CHINESE_VOICE), numbers);
        assert_eq!(spoken(&format!("{numbers}个")), format!("{numbers}个"));
        assert_eq!(prepare("3 km 4 5", CHINESE_VOICE), "3 km four five");
        let routed = routes("3 km 4 5", CHINESE_VOICE);
        assert_eq!(routed[0].language, ReadingLanguage::Chinese);
        assert!(routed[1..]
            .iter()
            .all(|route| route.language == ReadingLanguage::English));
    }

    #[test]
    fn month_recognition_is_bounded_and_keeps_complete_word_matching() {
        let word = "x".repeat(20_000);
        assert_eq!(spoken(&word), word);
        assert_eq!(
            spoken("SEPTEMBER 2, 2024 arrived"),
            "September second, twenty twenty-four arrived"
        );
        assert_eq!(
            spoken("Septemberish 2, 2024"),
            "Septemberish 2, two thousand twenty-four"
        );
    }
}
