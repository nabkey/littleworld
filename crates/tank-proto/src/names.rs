//! Stable generated names.
//!
//! A body's given name comes from its id; its family name from its lineage root
//! (founding ancestor). Pure functions of the ids, so every viewer and session agrees
//! and names cost nothing on the wire.

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

const STARTS: &[&str] = &[
    "A", "E", "I", "O", "U", "Ba", "Be", "Bri", "Ca", "Co", "Da", "De", "Ela", "Fa", "Fe", "Ga",
    "Ha", "He", "Ia", "Ka", "Ke", "La", "Le", "Li", "Lo", "Ma", "Me", "Mi", "Mo", "Na", "Ne", "Ni",
    "No", "Ori", "Pa", "Pe", "Ra", "Re", "Ri", "Ro", "Sa", "Se", "Si", "So", "Ta", "Te", "Ti",
    "To", "Va", "Ve", "Wi", "Ya", "Ze", "Hal", "Ys", "Tam", "Cel", "Dor", "Mar", "Bel",
];
const MIDS: &[&str] = &[
    "", "", "l", "n", "r", "s", "th", "v", "ss", "nn", "ll", "rr", "d", "m", "w", "sk",
];
const ENDS: &[&str] = &[
    "a", "e", "i", "o", "an", "en", "in", "on", "el", "il", "is", "as", "ar", "er", "eth", "ia",
    "ie", "y", "ra", "na", "la", "ric", "wen", "lin",
];

const FAMILY_HEADS: &[&str] = &[
    "Ash", "Bram", "Briar", "Cold", "Crow", "Dun", "Elder", "Fen", "Fern", "Gale", "Glen", "Hart",
    "Hazel", "Heath", "Holl", "Kestrel", "Lark", "Marrow", "Moss", "Oak", "Pike", "Quill", "Reed",
    "Rook", "Rowan", "Sedge", "Shaw", "Sloe", "Stone", "Thorn", "Tide", "Vale", "Wren", "Yarrow",
    "Alder", "Birch", "Cairn", "Ember", "Flint", "Hollow", "Lynd", "Mere", "Nettle", "Pell",
    "Rush", "Stour", "Teal", "Wold", "Barrow", "Combe", "Hythe", "Kell", "Linn", "Orme", "Sorrel",
];
const FAMILY_TAILS: &[&str] = &[
    "", "", "", "by", "ford", "well", "more", "ley", "wick", "combe", "ton", "holt", "worth",
    "croft", "wood", "brook",
];

fn pick<'a>(table: &[&'a str], h: u64) -> &'a str {
    table[(h % table.len() as u64) as usize]
}

/// A given name for a body, e.g. "Ilsa", "Oren", "Tamwen".
pub fn given(id: u64) -> String {
    let h = mix(id ^ 0x6769_7665_6e00);
    let start = pick(STARTS, h);
    let mid = pick(MIDS, h >> 16);
    let end = pick(ENDS, h >> 32);
    // Avoid vowel pile-ups like "Ia" + "" + "a".
    let mut s = String::with_capacity(12);
    s.push_str(start);
    if mid.is_empty() && ends_with_vowel(start) && starts_with_vowel(end) {
        s.push_str(pick(&["l", "r", "n", "s"], h >> 48));
    } else {
        s.push_str(mid);
    }
    s.push_str(end);
    s
}

/// A family name from a lineage root, e.g. "Marrow", "Ashby", "Fenwick".
pub fn family(root: u64) -> String {
    let h = mix(root ^ 0x6661_6d69_6c79);
    let head = pick(FAMILY_HEADS, h);
    let tail = pick(FAMILY_TAILS, h >> 20);
    if tail.is_empty() || head.ends_with(tail) {
        head.to_string()
    } else if head.ends_with(tail.chars().next().unwrap_or(' ')) {
        format!("{head}{}", &tail[1..])
    } else {
        format!("{head}{tail}")
    }
}

/// "Ilsa Marrow".
pub fn full(id: u64, root: u64) -> String {
    format!("{} {}", given(id), family(root))
}

/// "Ilsa Bremford" using an inherited/drifted surname, falling back to `family(root)`.
pub fn full_with_surname(id: u64, root: u64, surname: &str) -> String {
    if surname.is_empty() {
        full(id, root)
    } else {
        format!("{} {surname}", given(id))
    }
}

fn starts_with_vowel(s: &str) -> bool {
    s.starts_with(['a', 'e', 'i', 'o', 'u', 'y'])
}

fn ends_with_vowel(s: &str) -> bool {
    s.ends_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn deterministic() {
        assert_eq!(given(42), given(42));
        assert_eq!(family(7), family(7));
        assert_ne!(given(1), given(2));
    }

    #[test]
    fn names_look_like_names() {
        for id in 1..2000 {
            let g = given(id);
            assert!(g.len() >= 2 && g.len() <= 12, "{g}");
            assert!(g.chars().next().unwrap().is_uppercase(), "{g}");
            assert!(!g.contains("aa") && !g.contains("ii"), "{g}");
            let f = family(id);
            assert!(f.chars().next().unwrap().is_uppercase(), "{f}");
        }
    }

    #[test]
    fn few_duplicate_full_names() {
        // 10k bodies spread over 200 families.
        let mut seen = BTreeSet::new();
        let mut dups = 0;
        for id in 1..=10_000u64 {
            let root = 1 + id % 200;
            if !seen.insert(full(id, root)) {
                dups += 1;
            }
        }
        assert!(dups < 100, "{dups} duplicates in 10k");
    }

    #[test]
    fn print_some() {
        let s: Vec<String> = (1..12).map(|i| full(i * 7919, i)).collect();
        eprintln!("{}", s.join(", "));
    }
}
