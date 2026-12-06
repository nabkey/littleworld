//! The chronicle's voice: date first, past tense, plain and specific.

use tank_sim::Item;
use tank_sim::calendar::Date;

/// A head count for the middle of a sentence: "twelve souls", "15 souls", "one soul".
pub fn count(n: usize) -> String {
    const SMALL: [&str; 13] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve",
    ];
    let num = SMALL
        .get(n)
        .map(|s| s.to_string())
        .unwrap_or_else(|| thousands(n as u64));
    format!("{num} {}", if n == 1 { "soul" } else { "souls" })
}

/// A number with thousands separators: 2965 → "2,965".
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Roman numerals for telling apart peoples with the same name ("II", "III", ...).
pub fn ordinal(mut n: u32) -> String {
    const T: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

fn item(i: Item) -> &'static str {
    i.name()
}

pub fn first_trade(
    d: &Date,
    a: &str,
    b: &str,
    where_: &str,
    gave: Item,
    got: Item,
    tick: u64,
) -> String {
    let when = format!("{} {} of Year {}", d.part.name(), d.season.name(), d.year);
    if gave == got {
        format!(
            "In {when}, {a} and {b} first exchanged gifts of {}, {where_}.",
            item(gave)
        )
    } else {
        match tick % 2 {
            0 => format!(
                "In {when}, {a} and {b} first traded, {} for {}, {where_}.",
                item(gave),
                item(got)
            ),
            _ => format!(
                "In {when}, {where_}, {a} first traded {} to {b} for {}.",
                item(got),
                item(gave)
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_read_mid_sentence() {
        assert_eq!(super::count(12), "twelve souls");
        assert_eq!(super::count(15), "15 souls");
        assert_eq!(super::count(1), "one soul");
    }

    #[test]
    fn thousands_are_separated() {
        assert_eq!(super::thousands(7), "7");
        assert_eq!(super::thousands(2965), "2,965");
        assert_eq!(super::thousands(1234567), "1,234,567");
    }

    #[test]
    fn numerals_never_repeat() {
        let all: std::collections::BTreeSet<String> = (2..2000).map(super::ordinal).collect();
        assert_eq!(all.len(), 1998);
        assert_eq!(super::ordinal(14), "XIV");
    }
}
