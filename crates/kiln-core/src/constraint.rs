//! Which PHP versions a Composer constraint allows: `^8.2|^8.3`, `>=8.1 <8.4`.

type Version = [u64; 3];

/// `8.4.27`, `8.2`, `v8`: up to three numbers, a pre-release or stability suffix dropped.
fn parse_version(text: &str) -> Option<(Version, usize)> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let text = text.split(['-', '@', '+']).next()?;
    let mut parts = [0u64; 3];
    let mut count = 0;
    for part in text.split('.') {
        if count == 3 {
            // Composer allows a fourth number; it never matters for PHP.
            part.parse::<u64>().ok()?;
            continue;
        }
        parts[count] = part.parse().ok()?;
        count += 1;
    }
    (count > 0).then_some((parts, count))
}

/// The next version after the first `places` numbers: `bump([8,2,0], 1)` is `[9,0,0]`.
fn bump(v: Version, places: usize) -> Version {
    let mut out = [0; 3];
    out[..places].copy_from_slice(&v[..places]);
    out[places - 1] += 1;
    out
}

/// One constraint (`^8.2`, `>=8.1`, `8.3.*`) as an inclusive lower and exclusive upper
/// bound, or `!=`.
fn allows_one(token: &str, v: Version) -> Option<bool> {
    let token = token.split('@').next()?.trim();
    if token == "*" || token.is_empty() {
        return Some(true);
    }
    for (op, cmp) in [
        (">=", 0u8),
        ("<=", 1),
        ("!=", 2),
        ("==", 3),
        (">", 4),
        ("<", 5),
        ("=", 3),
    ] {
        if let Some(rest) = token.strip_prefix(op) {
            let (w, _) = parse_version(rest)?;
            return Some(match cmp {
                0 => v >= w,
                1 => v <= w,
                2 => v != w,
                3 => v == w,
                4 => v > w,
                _ => v < w,
            });
        }
    }
    if let Some(rest) = token.strip_prefix('^') {
        let (w, n) = parse_version(rest)?;
        // ^8.2 is >=8.2 <9; ^0.3 is >=0.3 <0.4.
        let places = w.iter().take(n).position(|&x| x != 0).map_or(n, |i| i + 1);
        return Some(v >= w && v < bump(w, places));
    }
    if let Some(rest) = token.strip_prefix('~') {
        let (w, n) = parse_version(rest)?;
        // ~8.2 is >=8.2 <9; ~8.2.1 is >=8.2.1 <8.3.
        let places = if n == 1 { 1 } else { n - 1 };
        return Some(v >= w && v < bump(w, places));
    }
    if let Some(rest) = token
        .strip_suffix(".*")
        .or_else(|| token.strip_suffix(".x"))
    {
        let (w, n) = parse_version(rest)?;
        return Some(v >= w && v < bump(w, n));
    }
    let (w, _) = parse_version(token)?;
    Some(v == w)
}

/// Whether `version` meets a Composer constraint (`^8.2|^8.3`, `>=8.1 <8.4`), or `None` if
/// the constraint isn't one Kiln reads.
#[must_use]
pub fn php_allows(constraint: &str, version: &str) -> Option<bool> {
    let (v, _) = parse_version(version)?;
    let mut any = false;
    for alternative in constraint.replace("||", "|").split('|') {
        let mut tokens: Vec<String> = Vec::new();
        for word in alternative.split([' ', ',']).filter(|w| !w.is_empty()) {
            // `>= 8.1`: an operator on its own belongs to the next word.
            match tokens.last_mut() {
                Some(last) if last.chars().all(|c| "<>=!^~".contains(c)) => last.push_str(word),
                _ => tokens.push(word.to_owned()),
            }
        }
        if tokens.is_empty() {
            return None;
        }
        let all = if tokens.len() == 3 && tokens[1] == "-" {
            // A hyphen range: `8.1 - 8.3` is >=8.1 and below 8.4.
            let (low, _) = parse_version(&tokens[0])?;
            let (high, n) = parse_version(&tokens[2])?;
            v >= low && if n < 3 { v < bump(high, n) } else { v <= high }
        } else {
            let mut all = true;
            for token in &tokens {
                all &= allows_one(token, v)?;
            }
            all
        };
        any |= all;
    }
    Some(any)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_constraints() {
        for (range, version, ok) in [
            ("^8.2", "8.4.27", Some(true)),
            ("^8.2", "8.1.30", Some(false)),
            ("^8.2", "9.0.0", Some(false)),
            ("~8.2.0", "8.2.9", Some(true)),
            ("~8.2.0", "8.3.0", Some(false)),
            ("~8.2", "8.9.0", Some(true)),
            (">=8.1 <8.4", "8.3.1", Some(true)),
            (">=8.1,<8.4", "8.4.0", Some(false)),
            (">= 8.1", "8.1.0", Some(true)),
            ("^7.4|^8.0", "8.3.0", Some(true)),
            ("^7.4 || ^8.0", "7.3.0", Some(false)),
            ("8.2.*", "8.2.4", Some(true)),
            ("8.2.*", "8.3.0", Some(false)),
            ("8.1 - 8.3", "8.3.20", Some(true)),
            ("8.1 - 8.3", "8.4.0", Some(false)),
            ("*", "8.4.1", Some(true)),
            ("^8.2@dev", "8.4.1", Some(true)),
            ("dev-main", "8.4.1", None),
            ("^8.x-dev", "8.4.1", None),
        ] {
            assert_eq!(php_allows(range, version), ok, "{range} against {version}");
        }
    }
}
