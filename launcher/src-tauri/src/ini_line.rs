/// One `key = value` assignment of a settings.ini line: the key as written and the byte span of
/// its value (quotes included, trailing whitespace and ; / # comment left out).
pub(crate) struct RowAssign<'a> {
    pub(crate) key: &'a str,
    pub(crate) raw_value: &'a str,
    pub(crate) value_start: usize,
    pub(crate) value_end: usize,
}

pub(crate) fn parse_row_assignment(line: &str) -> Option<RowAssign<'_>> {
    let b = line.as_bytes();
    let mut i = 0;
    // a BOM may sit before the first key (rig.rs coop_crash strips it the same way)
    if line.starts_with('\u{feff}') {
        i = '\u{feff}'.len_utf8();
    }
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let key_start = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    if i == key_start {
        return None;
    }
    let key = &line[key_start..i];
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i >= b.len() || b[i] != b'=' {
        return None;
    }
    i += 1;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let value_start = i;
    let value_end;
    if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
        let quote = b[i];
        i += 1;
        while i < b.len() && b[i] != quote {
            i += 1;
        }
        if i < b.len() {
            i += 1;
        }
        value_end = i;
    } else {
        while i < b.len() && b[i] != b';' && b[i] != b'#' {
            i += 1;
        }
        let mut end = i;
        while end > value_start && (b[end - 1] == b' ' || b[end - 1] == b'\t') {
            end -= 1;
        }
        value_end = end;
    }
    Some(RowAssign {
        key,
        raw_value: &line[value_start..value_end],
        value_start,
        value_end,
    })
}

pub(crate) fn unquote_trim(raw: &str) -> String {
    let t = raw.trim();
    let t = t
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .or_else(|| t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
        .unwrap_or(t);
    t.trim().to_owned()
}
