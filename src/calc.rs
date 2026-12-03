// SPDX-License-Identifier: GPL-3.0-only

//! Sums, unit conversions and timezone conversions typed into the popup's search:
//! "12*7", "(3+4)^2", "15% of 80", "5 km in mi", "30°C to F", "255 to hex", "14:00 UTC to CET".

use jiff::{ZonedDateTime, civil, tz::TimeZone};

/// What's typed, worked out: the number (to copy) and its unit, as
/// ("84", "") or ("3.10686", "mi"); None when it's neither.
/// `comma`: the region writes "1,5", so a comma is a decimal point too.
pub fn answer(query: &str, comma: bool) -> Option<(String, String)> {
    let query = query.trim();
    if let Some(tz) = convert_timezone(query) {
        return Some(tz);
    }
    if let Some(base) = convert_base(query, comma) {
        return Some((base, String::new()));
    }
    if let Some((value, unit)) = convert(query, comma) {
        return Some((format(value, comma), unit.to_string()));
    }
    let (tokens, has_radix) = tokens(query, comma)?;
    // A number alone (or a minus before it) isn't a sum, unless it used a radix literal (0xff) or function.
    let has_op = tokens.iter().skip(1).any(|t| !matches!(t, Tok::Num(_)));
    let has_func = tokens.iter().any(|t| matches!(t, Tok::Func(_)));
    if !has_radix && !has_op && !has_func {
        return None;
    }
    let value = eval_tokens(tokens)?;
    Some((format(value, comma), String::new()))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Func {
    Sqrt,
    Abs,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tok {
    Num(f64),
    Const(f64),
    Func(Func),
    /// + - * / ^ ( ), 'm' modulo, 'p' percent.
    Op(char),
}

fn number(s: &str, comma: bool) -> Option<f64> {
    let s = if comma { s.replace(',', ".") } else { s.to_string() };
    s.parse().ok().filter(|v: &f64| v.is_finite())
}

fn eval_tokens(tokens: Vec<Tok>) -> Option<f64> {
    let len = tokens.len();
    let mut parser = Parser { tokens, at: 0 };
    let value = parser.sum()?;
    (parser.at == len && value.is_finite()).then_some(value)
}

fn eval_expr(query: &str, comma: bool) -> Option<f64> {
    let (tokens, _) = tokens(query.trim(), comma)?;
    eval_tokens(tokens)
}

fn is_radix_digit(c: char, radix: u32) -> bool {
    c.is_digit(radix)
}

fn tokens(s: &str, comma: bool) -> Option<(Vec<Tok>, bool)> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut has_radix = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            _ if c.is_whitespace() => i += 1,
            '0' if i + 2 < chars.len() && matches!(chars[i + 1], 'x' | 'X' | 'b' | 'B' | 'o' | 'O') => {
                let radix = match chars[i + 1] {
                    'x' | 'X' => 16,
                    'b' | 'B' => 2,
                    _ => 8,
                };
                if is_radix_digit(chars[i + 2], radix) {
                    i += 2;
                    let start = i;
                    while i < chars.len() && (is_radix_digit(chars[i], radix) || chars[i] == '_') {
                        i += 1;
                    }
                    let digits: String = chars[start..i].iter().filter(|&&ch| ch != '_').collect();
                    let v = u64::from_str_radix(&digits, radix).ok()?;
                    has_radix = true;
                    out.push(Tok::Num(v as f64));
                } else {
                    out.push(Tok::Num(0.0));
                    i += 1;
                }
            }
            '0'..='9' | '.' | ',' if c != ',' || comma => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || (comma && chars[i] == ',')) {
                    i += 1;
                }
                out.push(Tok::Num(number(&chars[start..i].iter().collect::<String>(), comma)?));
            }
            '+' | '-' | '*' | '/' | '^' | '(' | ')' | '×' | '÷' => {
                out.push(Tok::Op(match c {
                    '×' => '*',
                    '÷' => '/',
                    _ => c,
                }));
                i += 1;
            }
            // A number or a bracket next: the remainder ("10 % 3"); else
            // a percent ("15% of 80", "50%*4").
            '%' => {
                let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                let modulo = next.is_some_and(|c| c.is_ascii_digit() || *c == '(' || *c == '.');
                out.push(Tok::Op(if modulo { 'm' } else { 'p' }));
                i += 1;
            }
            'π' => {
                out.push(Tok::Const(std::f64::consts::PI));
                i += 1;
            }
            _ if c.is_ascii_alphabetic() => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                match word.to_ascii_lowercase().as_str() {
                    "of" => out.push(Tok::Op('*')),
                    "pi" => out.push(Tok::Const(std::f64::consts::PI)),
                    "e" => out.push(Tok::Const(std::f64::consts::E)),
                    "sqrt" => out.push(Tok::Func(Func::Sqrt)),
                    "abs" => out.push(Tok::Func(Func::Abs)),
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    Some((out, has_radix))
}

/// sum := product (± product)*; product := unary ((* / % | implicit) unary)*;
/// unary := -unary | power; power := percent (^ unary)?;
/// percent := atom %?; atom := number | const | func(sum) | (sum).
struct Parser {
    tokens: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.tokens.get(self.at).copied()
    }

    fn eat(&mut self, op: char) -> bool {
        let found = self.peek() == Some(Tok::Op(op));
        self.at += found as usize;
        found
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat('+') {
                value += self.product()?;
            } else if self.eat('-') {
                value -= self.product()?;
            } else {
                return Some(value);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        loop {
            if self.eat('*') {
                value *= self.unary()?;
            } else if self.eat('/') {
                value /= self.unary()?;
            } else if self.eat('m') {
                value %= self.unary()?;
            } else if matches!(self.peek(), Some(Tok::Op('(') | Tok::Func(_) | Tok::Const(_)))
                || (self.at > 0 && self.tokens[self.at - 1] == Tok::Op(')') && matches!(self.peek(), Some(Tok::Num(_))))
            {
                value *= self.unary()?;
            } else {
                return Some(value);
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.unary()?);
        }
        if self.eat('+') {
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.percent()?;
        // Right to left: 2^3^2 is 2^9.
        if self.eat('^') { Some(base.powf(self.unary()?)) } else { Some(base) }
    }

    fn percent(&mut self) -> Option<f64> {
        let value = self.atom()?;
        Some(if self.eat('p') { value / 100.0 } else { value })
    }

    fn atom(&mut self) -> Option<f64> {
        match self.peek()? {
            Tok::Num(n) | Tok::Const(n) => {
                self.at += 1;
                Some(n)
            }
            Tok::Func(f) => {
                self.at += 1;
                if !self.eat('(') {
                    return None;
                }
                let value = self.sum()?;
                if !(self.eat(')') || self.at == self.tokens.len()) {
                    return None;
                }
                Some(match f {
                    Func::Sqrt => value.sqrt(),
                    Func::Abs => value.abs(),
                })
            }
            Tok::Op('(') => {
                self.at += 1;
                let value = self.sum()?;
                // An unclosed bracket at the end: closed, as typing goes.
                (self.eat(')') || self.at == self.tokens.len()).then_some(value)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Length,
    Mass,
    Temperature,
    Volume,
    Time,
    Data,
    Speed,
    Area,
}

/// A unit: its names, kind, shown name, and how it maps to its kind's
/// base: base = value * scale + offset.
struct Unit {
    names: &'static [&'static str],
    kind: Kind,
    shown: &'static str,
    scale: f64,
    offset: f64,
}

const fn unit(names: &'static [&'static str], kind: Kind, shown: &'static str, scale: f64) -> Unit {
    Unit { names, kind, shown, scale, offset: 0.0 }
}

const UNITS: &[Unit] = &[
    unit(&["km", "kilometer", "kilometers", "kilometre", "kilometres"], Kind::Length, "km", 1000.0),
    unit(&["m", "meter", "meters", "metre", "metres"], Kind::Length, "m", 1.0),
    unit(&["cm"], Kind::Length, "cm", 0.01),
    unit(&["mm"], Kind::Length, "mm", 0.001),
    unit(&["mi", "mile", "miles"], Kind::Length, "mi", 1609.344),
    unit(&["ft", "foot", "feet"], Kind::Length, "ft", 0.3048),
    unit(&["in", "inch", "inches"], Kind::Length, "in", 0.0254),
    unit(&["yd", "yard", "yards"], Kind::Length, "yd", 0.9144),
    unit(&["kg", "kilogram", "kilograms"], Kind::Mass, "kg", 1000.0),
    unit(&["g", "gram", "grams"], Kind::Mass, "g", 1.0),
    unit(&["lb", "lbs", "pound", "pounds"], Kind::Mass, "lb", 453.59237),
    unit(&["oz", "ounce", "ounces"], Kind::Mass, "oz", 28.349523125),
    unit(&["c", "celsius"], Kind::Temperature, "°C", 1.0),
    Unit { names: &["f", "fahrenheit"], kind: Kind::Temperature, shown: "°F", scale: 5.0 / 9.0, offset: -32.0 * 5.0 / 9.0 },
    Unit { names: &["k", "kelvin"], kind: Kind::Temperature, shown: "K", scale: 1.0, offset: -273.15 },
    unit(&["l", "liter", "liters", "litre", "litres"], Kind::Volume, "l", 1.0),
    unit(&["ml"], Kind::Volume, "ml", 0.001),
    unit(&["gal", "gallon", "gallons"], Kind::Volume, "gal", 3.785411784),
    unit(&["s", "sec", "second", "seconds"], Kind::Time, "s", 1.0),
    unit(&["min", "minute", "minutes"], Kind::Time, "min", 60.0),
    unit(&["h", "hr", "hour", "hours"], Kind::Time, "h", 3600.0),
    unit(&["d", "day", "days"], Kind::Time, "day", 86400.0),
    unit(&["b", "byte", "bytes"], Kind::Data, "B", 1.0),
    unit(&["kb"], Kind::Data, "KB", 1e3),
    unit(&["mb"], Kind::Data, "MB", 1e6),
    unit(&["gb"], Kind::Data, "GB", 1e9),
    unit(&["tb"], Kind::Data, "TB", 1e12),
    unit(&["kib"], Kind::Data, "KiB", 1024.0),
    unit(&["mib"], Kind::Data, "MiB", 1048576.0),
    unit(&["gib"], Kind::Data, "GiB", 1073741824.0),
    unit(&["tib"], Kind::Data, "TiB", 1099511627776.0),
    unit(&["bit", "bits"], Kind::Data, "bit", 0.125),
    unit(&["kbit"], Kind::Data, "kbit", 125.0),
    unit(&["mbit"], Kind::Data, "Mbit", 125_000.0),
    unit(&["gbit"], Kind::Data, "Gbit", 125_000_000.0),
    unit(&["m/s", "mps"], Kind::Speed, "m/s", 1.0),
    unit(&["km/h", "kmh", "kph"], Kind::Speed, "km/h", 1.0 / 3.6),
    unit(&["mph"], Kind::Speed, "mph", 0.44704),
    unit(&["kn", "knot", "knots"], Kind::Speed, "kn", 0.5144444444444445),
    unit(&["m2", "m²", "sqm"], Kind::Area, "m²", 1.0),
    unit(&["cm2", "cm²"], Kind::Area, "cm²", 1e-4),
    unit(&["km2", "km²"], Kind::Area, "km²", 1e6),
    unit(&["ft2", "ft²", "sqft"], Kind::Area, "ft²", 0.09290304),
    unit(&["ha", "hectare", "hectares"], Kind::Area, "ha", 1e4),
    unit(&["acre", "acres"], Kind::Area, "acre", 4046.8564224),
];

fn find(name: &str) -> Option<&'static Unit> {
    let name = name.trim_start_matches('°').to_lowercase();
    UNITS.iter().find(|u| u.names.contains(&name.as_str()))
}

fn is_connector(word: &str) -> bool {
    matches!(word.to_ascii_lowercase().as_str(), "in" | "to" | "->" | "=" | "as")
}

/// Tokenizes whitespace-separated chunks along with their byte spans.
fn word_spans(s: &str) -> Vec<(usize, usize, &str)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            if let Some(st) = start.take() {
                spans.push((st, i, &s[st..i]));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(st) = start {
        spans.push((st, s.len(), &s[st..]));
    }
    spans
}

fn resolve_tz(name: &str) -> Option<TimeZone> {
    let lower = name.to_ascii_lowercase();
    let iana = match lower.as_str() {
        "utc" | "gmt" | "z" => "UTC",
        "cet" | "cest" | "berlin" | "paris" => "Europe/Berlin",
        "budapest" => "Europe/Budapest",
        "london" | "bst" => "Europe/London",
        "est" | "edt" | "ny" | "newyork" => "America/New_York",
        "cst" | "cdt" => "America/Chicago",
        "mst" | "mdt" => "America/Denver",
        "pst" | "pdt" | "la" => "America/Los_Angeles",
        "jst" | "tokyo" => "Asia/Tokyo",
        "ist" => "Asia/Kolkata",
        "aest" | "aedt" | "sydney" => "Australia/Sydney",
        "local" => return Some(TimeZone::system()),
        _ => return TimeZone::get(name).ok(),
    };
    TimeZone::get(iana).ok()
}

fn parse_clock(s: &str) -> Option<civil::Time> {
    let (h, m) = s.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then(|| civil::time(h, m, 0, 0))
}

/// Converts "14:00 UTC to CET", "now in Tokyo", etc. relative to `now`.
fn convert_timezone_at(query: &str, now: &ZonedDateTime) -> Option<(String, String)> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let (src_zoned, dst_tz) = match words.as_slice() {
        [first, prep, dst] if first.eq_ignore_ascii_case("now") && is_connector(prep) => {
            (now.clone(), resolve_tz(dst)?)
        }
        [time_str, src, dst] => {
            let time = parse_clock(time_str)?;
            let src_tz = resolve_tz(src)?;
            let dst_tz = resolve_tz(dst)?;
            let src_date = now.with_time_zone(src_tz.clone()).date();
            (src_date.to_datetime(time).to_zoned_datetime(src_tz).ok()?, dst_tz)
        }
        [time_str, src, prep, dst] if is_connector(prep) => {
            let time = parse_clock(time_str)?;
            let src_tz = resolve_tz(src)?;
            let dst_tz = resolve_tz(dst)?;
            let src_date = now.with_time_zone(src_tz.clone()).date();
            (src_date.to_datetime(time).to_zoned_datetime(src_tz).ok()?, dst_tz)
        }
        _ => return None,
    };
    let dst_zoned = src_zoned.with_time_zone(dst_tz);
    let hm = format!("{:02}:{:02}", dst_zoned.hour(), dst_zoned.minute());
    let day_shift = dst_zoned.date().since(src_zoned.date()).map(|s| s.get_days()).unwrap_or(0);
    let text = match day_shift {
        0 => hm,
        d if d > 0 => format!("{hm} (+{d}d)"),
        d => format!("{hm} ({d}d)"),
    };
    let label = dst_zoned.strftime("%Z").to_string();
    Some((text, label))
}

fn convert_timezone(query: &str) -> Option<(String, String)> {
    convert_timezone_at(query, &ZonedDateTime::now())
}

/// "<expr or number> [in|to|->|=|as] hex|bin|oct|dec"
fn convert_base(query: &str, comma: bool) -> Option<String> {
    let spans = word_spans(query);
    let (prefix_end, target) = match spans.as_slice() {
        [.., (_, _, _), (p_start, _, prep), (_, _, to)] if is_connector(prep) => (*p_start, *to),
        [.., (_, _, _), (t_start, _, to)] => (*t_start, *to),
        _ => return None,
    };
    let radix = match target.to_ascii_lowercase().as_str() {
        "hex" => 16,
        "bin" => 2,
        "oct" => 8,
        "dec" => 10,
        _ => return None,
    };
    let val = eval_expr(&query[..prefix_end], comma)?;
    if !val.is_finite() || val.fract() != 0.0 || val < i64::MIN as f64 || val >= 9223372036854775808.0 {
        return None;
    }
    let n = val as i64;
    let abs = n.unsigned_abs();
    let formatted = match radix {
        16 => format!("0x{abs:x}"),
        2 => format!("0b{abs:b}"),
        8 => format!("0o{abs:o}"),
        _ => abs.to_string(),
    };
    Some(if n < 0 { format!("-{formatted}") } else { formatted })
}

/// "5 km mi", "5km in mi", "30°C to F", "(10+5) km to mi": the number in the second unit.
fn convert(query: &str, comma: bool) -> Option<(f64, &'static str)> {
    let spans = word_spans(query);
    // Expression before trailing unit tokens: "(10+5) km to mi", "100 km/h to mph", "2*5 km mi".
    if let Some((prefix_end, from, to)) = match spans.as_slice() {
        [_, .., (f_start, _, from), (_, _, prep), (_, _, to)] if is_connector(prep) => Some((*f_start, *from, *to)),
        [_, .., (f_start, _, from), (_, _, to)] => Some((*f_start, *from, *to)),
        _ => None,
    } {
        if let (Some(from), Some(to)) = (find(from), find(to)) {
            if from.kind == to.kind {
                if let Some(value) = eval_expr(&query[..prefix_end], comma) {
                    return Some(((value * from.scale + from.offset - to.offset) / to.scale, to.shown));
                }
            }
        }
    }

    // Glued number and unit: "5km to mi", "30°C to F".
    let end = query
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (comma && c == ',') || (i == 0 && c == '-')))
        .map_or(query.len(), |(i, _)| i);
    let value = number(&query[..end], comma)?;
    let words: Vec<&str> = query[end..].split_whitespace().collect();
    let (from, to) = match words[..] {
        [from, to] => (from, to),
        // "in" between is a word; as one of two, inches.
        [from, prep, to] if is_connector(prep) => (from, to),
        _ => return None,
    };
    let (from, to) = (find(from)?, find(to)?);
    (from.kind == to.kind).then(|| ((value * from.scale + from.offset - to.offset) / to.scale, to.shown))
}

/// Up to six significant digits, no trailing zeros: 3.10686, 84, 0.333333.
pub fn format(value: f64, comma: bool) -> String {
    let size = value.abs();
    let text = if size != 0.0 && !(1e-6..1e15).contains(&size) {
        // 1.5e20, not 1.50000e20.
        let text = format!("{value:.5e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        format!("{}e{exponent}", mantissa.trim_end_matches('0').trim_end_matches('.'))
    } else {
        let digits = if size == 0.0 { 1 } else { size.log10().floor() as i32 + 1 };
        let decimals = (6 - digits).clamp(0, 12) as usize;
        let text = format!("{:.*}", decimals, value + 0.0);
        let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text };
        // -0.0000001 rounds to "-0".
        if text == "-0" { "0".into() } else { text }
    };
    if comma { text.replace('.', ",") } else { text }
}

#[cfg(test)]
mod tests {
    use super::answer;

    fn sum(q: &str) -> Option<String> {
        answer(q, false).map(|(v, u)| if u.is_empty() { v } else { format!("{v} {u}") })
    }

    #[test]
    fn sums() {
        assert_eq!(sum("12*7").as_deref(), Some("84"));
        assert_eq!(sum("(3+4)^2").as_deref(), Some("49"));
        assert_eq!(sum("1 + 2 * 3").as_deref(), Some("7"));
        assert_eq!(sum("-2^2").as_deref(), Some("-4"));
        assert_eq!(sum("2^3^2").as_deref(), Some("512"));
        assert_eq!(sum("1/3").as_deref(), Some("0.333333"));
        assert_eq!(sum("10 % 3").as_deref(), Some("1"));
        assert_eq!(sum("15% of 80").as_deref(), Some("12"));
        assert_eq!(sum("15% OF 80").as_deref(), Some("12"));
        assert_eq!(sum("15% Of 80").as_deref(), Some("12"));
        assert_eq!(sum("50%*4").as_deref(), Some("2"));
        assert_eq!(sum("0.1+0.2").as_deref(), Some("0.3"));
        assert_eq!(sum("(1+2").as_deref(), Some("3"));
        assert_eq!(sum("2(3+4)").as_deref(), Some("14"));
        assert_eq!(sum("(1+2)(3+4)").as_deref(), Some("21"));
        assert_eq!(sum("(1+2)3").as_deref(), Some("9"));
        assert_eq!(sum("2pi").as_deref(), Some("6.28319"));
        assert_eq!(sum("2π").as_deref(), Some("6.28319"));
        assert_eq!(sum("sqrt(16)").as_deref(), Some("4"));
        assert_eq!(sum("2sqrt(9)").as_deref(), Some("6"));
        assert_eq!(sum("abs(-5)").as_deref(), Some("5"));
        assert_eq!(sum("e^0").as_deref(), Some("1"));
        assert_eq!(answer("1,5*2", true).map(|a| a.0).as_deref(), Some("3"));
        assert_eq!(answer("1/4", true).map(|a| a.0).as_deref(), Some("0,25"));
        // Not sums: words, a lone number, a division by zero, overflow, imaginary.
        assert_eq!(sum("wi-fi"), None);
        assert_eq!(sum("42"), None);
        assert_eq!(sum("-5"), None);
        assert_eq!(sum("1/0"), None);
        assert_eq!(sum("3+"), None);
        assert_eq!(sum("1,5*2"), None);
        assert_eq!(sum("10^400"), None);
        assert_eq!(sum("sqrt(-1)"), None);
        assert_eq!(sum("2 3"), None);
    }

    #[test]
    fn formatting_and_bases() {
        assert_eq!(super::format(-0.0, false), "0");
        assert_eq!(sum("0 - 0.0000001").as_deref(), Some("-1e-7"));
        assert_eq!(sum("1e20"), None);
        assert_eq!(sum("10^20").as_deref(), Some("1e20"));
        assert_eq!(sum("10^-8").as_deref(), Some("1e-8"));
        assert_eq!(sum("0xff").as_deref(), Some("255"));
        assert_eq!(sum("0xff + 1").as_deref(), Some("256"));
        assert_eq!(sum("0b1010").as_deref(), Some("10"));
        assert_eq!(sum("0o77").as_deref(), Some("63"));
        assert_eq!(sum("255 to hex").as_deref(), Some("0xff"));
        assert_eq!(sum("255 to bin").as_deref(), Some("0b11111111"));
        assert_eq!(sum("255 to oct").as_deref(), Some("0o377"));
        assert_eq!(sum("0xff to dec").as_deref(), Some("255"));
        assert_eq!(sum("-16 to hex").as_deref(), Some("-0x10"));
        assert_eq!(sum("(10+5) hex").as_deref(), Some("0xf"));
    }

    #[test]
    fn conversions() {
        assert_eq!(sum("5 km mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(sum("5 km in mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(sum("5km to mi").as_deref(), Some("3.10686 mi"));
        assert_eq!(sum("(10+5) km to mi").as_deref(), Some("9.32057 mi"));
        assert_eq!(sum("2*5 km mi").as_deref(), Some("6.21371 mi"));
        assert_eq!(sum("30 c f").as_deref(), Some("86 °F"));
        assert_eq!(sum("30°C to F").as_deref(), Some("86 °F"));
        assert_eq!(sum("-40 f c").as_deref(), Some("-40 °C"));
        assert_eq!(sum("0 c k").as_deref(), Some("273.15 K"));
        assert_eq!(sum("70 kg lb").as_deref(), Some("154.324 lb"));
        assert_eq!(sum("2 h min").as_deref(), Some("120 min"));
        assert_eq!(sum("1 GB MB").as_deref(), Some("1000 MB"));
        assert_eq!(sum("1 GiB MiB").as_deref(), Some("1024 MiB"));
        assert_eq!(sum("100 mbit mb").as_deref(), Some("12.5 MB"));
        assert_eq!(sum("100 km/h to mph").as_deref(), Some("62.1371 mph"));
        assert_eq!(sum("10 m/s km/h").as_deref(), Some("36 km/h"));
        assert_eq!(sum("1 ha m2").as_deref(), Some("10000 m²"));
        assert_eq!(sum("12 in cm").as_deref(), Some("30.48 cm"));
        assert_eq!(sum("1 gal l").as_deref(), Some("3.78541 l"));
        assert_eq!(answer("2,5 km m", true).map(|a| a.0).as_deref(), Some("2500"));
        assert_eq!(answer("(1,5+1) km m", true).map(|a| a.0).as_deref(), Some("2500"));
        // Kinds that don't meet, and unknown units.
        assert_eq!(sum("5 km kg"), None);
        assert_eq!(sum("5 km parsec"), None);
    }

    #[test]
    fn timezone_conversions() {
        let winter: jiff::ZonedDateTime = "2026-01-15T12:00:00Z[UTC]".parse().unwrap();
        assert_eq!(super::convert_timezone_at("14:00 UTC to CET", &winter), Some(("15:00".into(), "CET".into())));
        assert_eq!(super::convert_timezone_at("14:00 UTC EST", &winter), Some(("09:00".into(), "EST".into())));
        assert_eq!(super::convert_timezone_at("20:00 UTC to Tokyo", &winter), Some(("05:00 (+1d)".into(), "JST".into())));
        assert_eq!(super::convert_timezone_at("02:00 UTC to EST", &winter), Some(("21:00 (-1d)".into(), "EST".into())));
        assert_eq!(super::convert_timezone_at("now in Tokyo", &winter), Some(("21:00".into(), "JST".into())));
        assert_eq!(
            super::convert_timezone_at("14:00 Europe/Budapest to America/New_York", &winter),
            Some(("08:00".into(), "EST".into()))
        );
        // Summer DST labels reflect CEST / EDT instead of hardcoded standard-time names.
        let summer: jiff::ZonedDateTime = "2026-07-15T12:00:00Z[UTC]".parse().unwrap();
        assert_eq!(super::convert_timezone_at("14:00 UTC to Paris", &summer), Some(("16:00".into(), "CEST".into())));
        assert_eq!(super::convert_timezone_at("14:00 UTC to NY", &summer), Some(("10:00".into(), "EDT".into())));

        assert_eq!(super::convert_timezone_at("14:00 UTC to Nowhere", &winter), None);
        assert_eq!(super::convert_timezone_at("25:00 UTC to CET", &winter), None);
    }
}
