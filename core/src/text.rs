//! Text for cells: short, on one line, and without characters that change what
//! is around them.

/// Characters of one cell.
pub const MAX_CELL: usize = 300;

/// Makes text from a file fit for one line of `limit` characters.
pub fn clean(text: &str, limit: usize) -> String {
    let mut out = String::with_capacity(text.len().min(limit * 4));
    let mut chars = text.chars().peekable();
    let mut count = 0;
    while let Some(c) = chars.next() {
        if count == limit {
            out.push('…');
            break;
        }
        count += 1;
        match c {
            '\r' if chars.peek() == Some(&'\n') => count -= 1,
            '\n' | '\r' => out.push('↵'),
            '\t' => out.push(' '),
            // Marks that would turn the direction of the text around.
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => out.push('\u{fffd}'),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

pub fn cell(text: &str) -> String {
    clean(text, MAX_CELL)
}

pub fn name(text: &str) -> String {
    clean(text, 120)
}

/// Text from bytes that should be UTF-8. Looks only at the part that is shown.
pub fn from_bytes(bytes: &[u8]) -> String {
    let part = &bytes[..bytes.len().min(MAX_CELL * 4 + 8)];
    cell(&String::from_utf8_lossy(part))
}

/// 1234567 -> "1,234,567"
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn count(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", grouped(n), if n == 1 { one } else { many })
}

/// Decimal units, as Finder has them.
pub fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    let mut value = bytes as f64;
    let mut unit = "";
    for next in ["kB", "MB", "GB", "TB", "PB", "EB"] {
        if value < 999.5 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    if value < 9.95 { format!("{value:.1} {unit}") } else { format!("{value:.0} {unit}") }
}
