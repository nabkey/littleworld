//! Inherited surnames with historical phonological drift and two-parent house fusion.
//!
//! Founders receive a `HEAD + TAIL` name matching `tank_proto::names::family(root)`.
//! Across generations, surnames occasionally shift via curated sound changes
//! (vowel reduction, consonant lenition, suffix erosion) and fuse (`head(A) + tail(B)`)
//! when two distinct houses breed together.

use crate::rng::Rng;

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

/// Known suffixes (original + common eroded forms), longest first, for splitting compounds.
const SPLIT_TAILS: &[&str] = &[
    "worth", "werth", "combe", "brook", "croft", "woth", "ford", "fort", "vord", "well", "wall",
    "more", "mere", "wick", "wich", "holt", "hold", "wood", "wode", "brok", "crof", "ley", "lea",
    "ton", "tun", "den", "com", "cum", "wel", "mor", "wod", "bie", "by", "ly", "ik",
];

/// Curated phonological shifts: `(from, to)` applied inside the lowercase body of a surname.
const SOUND_SHIFTS: &[(&str, &str)] = &[
    // Suffix erosion
    ("worth", "werth"),
    ("werth", "woth"),
    ("combe", "com"),
    ("brook", "brok"),
    ("wick", "wich"),
    ("ford", "fort"),
    ("fort", "vord"),
    ("ley", "ly"),
    ("ly", "lea"),
    ("well", "wel"),
    ("wood", "wod"),
    ("more", "mor"),
    ("holt", "hold"),
    ("croft", "crof"),
    ("ton", "tun"),
    ("ton", "den"),
    ("by", "bie"),
    // Vowel shifts & unstressed reduction
    ("an", "en"),
    ("en", "in"),
    ("en", "an"),
    ("ar", "er"),
    ("er", "ar"),
    ("or", "er"),
    ("or", "ur"),
    ("ea", "e"),
    ("oo", "o"),
    ("ow", "o"),
    ("ai", "a"),
    ("a", "e"),
    ("e", "i"),
    ("o", "u"),
    ("o", "a"),
    ("i", "e"),
    // Consonant lenition, voicing & geminate simplification
    ("ll", "l"),
    ("rr", "r"),
    ("ss", "s"),
    ("nn", "n"),
    ("th", "t"),
    ("th", "d"),
    ("d", "t"),
    ("t", "d"),
    ("f", "v"),
    ("b", "p"),
    ("k", "g"),
    ("c", "k"),
];

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn pick<'a>(table: &[&'a str], h: u64) -> &'a str {
    table[(h % table.len() as u64) as usize]
}

/// Initial founder surname matching `tank_proto::names::family(root)`.
pub fn initial(root: u64) -> String {
    let h = mix(root ^ 0x6661_6d69_6c79);
    let head = pick(FAMILY_HEADS, h);
    let tail = pick(FAMILY_TAILS, h >> 20);
    join_parts(head, tail)
}

fn join_parts(head: &str, tail: &str) -> String {
    if tail.is_empty() || head.ends_with(tail) {
        capitalise(head)
    } else if head
        .chars()
        .last()
        .zip(tail.chars().next())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(&b))
    {
        capitalise(&format!("{head}{}", &tail[1..]))
    } else {
        capitalise(&format!("{head}{tail}"))
    }
}

fn capitalise(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!(
            "{}{}",
            c.to_ascii_uppercase(),
            chars.as_str().to_ascii_lowercase()
        ),
        None => String::new(),
    }
}

fn valid_surname(s: &str) -> bool {
    let len = s.len();
    if !(4..=12).contains(&len) || !s.is_ascii() {
        return false;
    }
    let b = s.as_bytes();
    // No triple identical letters, no 3+ consecutive vowels, no 4+ consecutive consonants,
    // and must contain at least one vowel.
    let mut has_vowel = false;
    let mut v_run = 0u8;
    let mut c_run = 0u8;
    for i in 0..len {
        let c = b[i].to_ascii_lowercase();
        if matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'y') {
            has_vowel = true;
            v_run += 1;
            c_run = 0;
            if v_run >= 3 {
                return false;
            }
        } else {
            c_run += 1;
            v_run = 0;
            if c_run >= 4 {
                return false;
            }
        }
        if i >= 2 && b[i].eq_ignore_ascii_case(&b[i - 1]) && b[i].eq_ignore_ascii_case(&b[i - 2]) {
            return false;
        }
    }
    has_vowel
}

/// Apply one curated phonological shift to `name`, preserving its initial letter and readability.
pub fn drift(name: &str, rng: &mut Rng) -> String {
    if name.len() < 4 || !name.is_ascii() {
        return name.to_string();
    }
    let lower = name.to_ascii_lowercase();
    let mut candidates: Vec<String> = Vec::new();
    for &(from, to) in SOUND_SHIFTS {
        // Prefer shifts after index 0 so the family's initial sound stays recognizable.
        let mut start = 1;
        while start + from.len() <= lower.len() {
            if let Some(rel) = lower[start..].find(from) {
                let pos = start + rel;
                let mut next = String::with_capacity(lower.len() + to.len());
                next.push_str(&lower[..pos]);
                next.push_str(to);
                next.push_str(&lower[pos + from.len()..]);
                let cand = capitalise(&next);
                if cand != name && valid_surname(&cand) {
                    candidates.push(cand);
                }
                start = pos + 1;
            } else {
                break;
            }
        }
    }
    if candidates.is_empty() {
        name.to_string()
    } else {
        candidates[rng.below(candidates.len() as u32) as usize].clone()
    }
}

fn split_head_tail(name: &str) -> (&str, &str) {
    let lower = name.to_ascii_lowercase();
    for &t in SPLIT_TAILS {
        if lower.len() >= t.len() + 3 && lower.ends_with(t) {
            let cut = name.len() - t.len();
            return (&name[..cut], &name[cut..]);
        }
    }
    // Fallback: split near the middle so monosyllabic/root names can still fuse cleanly.
    let mid = (name.len() / 2).clamp(2, name.len().saturating_sub(2).max(2));
    (&name[..mid], &name[mid..])
}

/// Blend two distinct parent surnames (`head(A) + tail(B)` or vice versa).
pub fn fuse(a: &str, b: &str, rng: &mut Rng) -> String {
    if a.is_empty() {
        return b.to_string();
    }
    if b.is_empty() || a.eq_ignore_ascii_case(b) {
        return a.to_string();
    }
    let (ha, ta) = split_head_tail(a);
    let (hb, tb) = split_head_tail(b);
    let mut options: Vec<String> = Vec::with_capacity(2);
    for (h, t) in [(ha, tb), (hb, ta)] {
        let joined = join_parts(h, t);
        if valid_surname(&joined)
            && !joined.eq_ignore_ascii_case(a)
            && !joined.eq_ignore_ascii_case(b)
        {
            options.push(joined);
        }
    }
    if options.is_empty() {
        if rng.chance(0.5) {
            a.to_string()
        } else {
            b.to_string()
        }
    } else {
        options[rng.below(options.len() as u32) as usize].clone()
    }
}

/// Inherit a surname from one or two parents, with rare phonological drift (~1.5% intra-line)
/// and more frequent house fusion (~25%) + drift (~3%) when two distinct houses breed.
pub fn inherit(a: &str, b: Option<&str>, rng: &mut Rng) -> String {
    let a_empty = a.is_empty();
    let b_str = b.unwrap_or("");
    let b_empty = b_str.is_empty();
    if a_empty && b_empty {
        return String::new();
    }
    if a_empty {
        return b_str.to_string();
    }
    if b_empty || a.eq_ignore_ascii_case(b_str) {
        if rng.chance(0.015) {
            drift(a, rng)
        } else {
            a.to_string()
        }
    } else if rng.chance(0.25) {
        let fused = fuse(a, b_str, rng);
        if rng.chance(0.10) {
            drift(&fused, rng)
        } else {
            fused
        }
    } else {
        let base = if rng.chance(0.5) { a } else { b_str };
        if rng.chance(0.03) {
            drift(base, rng)
        } else {
            base.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_produces_readable_variants() {
        let mut rng = Rng::from_seed(42);
        for base in ["Bramworth", "Stoneford", "Fenwick", "Marrow", "Ashby"] {
            let d = drift(base, &mut rng);
            assert_ne!(d, base);
            assert!(valid_surname(&d), "invalid drift {base} -> {d}");
        }
    }

    #[test]
    fn fuse_blends_distinct_houses() {
        let mut rng = Rng::from_seed(7);
        let f = fuse("Bramworth", "Stoneford", &mut rng);
        assert!(
            f == "Bramford" || f == "Stoneworth",
            "unexpected fusion {f}"
        );
        let f2 = fuse("Fenwick", "Ashby", &mut rng);
        assert!(f2 == "Fenby" || f2 == "Ashwick", "unexpected fusion {f2}");
    }

    #[test]
    fn inherit_drifts_more_often_across_houses() {
        let mut rng = Rng::from_seed(11);
        let mut same_changed = 0;
        let mut diff_changed = 0;
        for _ in 0..1000 {
            if inherit("Bramworth", Some("Bramworth"), &mut rng) != "Bramworth" {
                same_changed += 1;
            }
            let c = inherit("Bramworth", Some("Stoneford"), &mut rng);
            if c != "Bramworth" && c != "Stoneford" {
                diff_changed += 1;
            }
        }
        assert!(
            same_changed > 2 && same_changed < 50,
            "same_changed={same_changed}"
        );
        assert!(
            diff_changed > 150 && diff_changed < 400,
            "diff_changed={diff_changed}"
        );
    }
}
