//! ADIF 3 reading and writing. Unknown fields are kept and written back.

use std::collections::BTreeMap;

pub type Record = BTreeMap<String, String>;

/// Records after the header. Field names are upper-cased. Returns an error
/// only when the text is not ADIF at all or a field is truncated.
pub fn parse(text: &str) -> Result<Vec<Record>, String> {
    let mut records = Vec::new();
    let mut current = Record::new();
    let mut at = 0;
    let mut in_header = !text.trim_start().starts_with('<');
    let mut tags = 0;
    while let Some(open) = text[at..].find('<').map(|i| at + i) {
        let Some(close) = text[open..].find('>').map(|i| open + i) else { break };
        let tag = &text[open + 1..close];
        at = close + 1;
        let mut parts = tag.split(':');
        let name = parts.next().unwrap_or("").trim().to_ascii_uppercase();
        match parts.next() {
            None if name == "EOH" => {
                in_header = false;
                current.clear();
            }
            None if name == "EOR" => {
                if !current.is_empty() {
                    records.push(std::mem::take(&mut current));
                }
                tags += 1;
            }
            None => {}
            Some(length) => {
                let length: usize = length.trim().parse().map_err(|_| format!("Bad length in <{tag}>."))?;
                // Lengths are bytes in most programs, characters in a few.
                let end = match text.get(at..at.saturating_add(length)) {
                    Some(_) => at + length,
                    None => text[at..]
                        .char_indices()
                        .map(|(i, _)| at + i)
                        .chain([text.len()])
                        .nth(length)
                        .ok_or_else(|| format!("Field <{tag}> runs past the end."))?,
                };
                if !in_header && !name.is_empty() {
                    current.insert(name, text[at..end].to_string());
                }
                at = end;
                tags += 1;
            }
        }
    }
    if tags == 0 {
        return Err("No ADIF fields found.".into());
    }
    if !current.is_empty() {
        return Err("The last record has no <EOR>; the file may be truncated.".into());
    }
    Ok(records)
}

pub fn write_field(out: &mut String, name: &str, value: &str) {
    if !value.is_empty() {
        out.push_str(&format!("<{name}:{}>{value} ", value.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headers_types_unicode_and_reports_truncation() {
        let text = "header <x:1>y <EOH>\n<call:5>N0XYZ <NAME:6:S>José!<eor>\n";
        // "José!" is 6 bytes.
        let r = parse(text).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["CALL"], "N0XYZ");
        assert_eq!(r[0]["NAME"], "José!");
        assert!(!r[0].contains_key("X"));
        assert!(parse("<CALL:50>N0XYZ<EOR>").is_err());
        assert!(parse("<CALL:5>N0XYZ").is_err());
        assert!(parse("hello").is_err());
    }
}
