//! Macro expansion: a fixed set of variables, substituted as text. There is no
//! command execution, file access or recursion, so received or imported macro
//! text is harmless.

pub struct Values<'a> {
    pub mycall: &'a str,
    pub mygrid: &'a str,
    pub call: &'a str,
    pub rst: &'a str,
    /// Contest serial number and whole sent exchange; empty outside a contest.
    pub serial: &'a str,
    pub exchange: &'a str,
}

pub const DEFAULTS: &[(&str, &str)] = &[
    ("CQ", "CQ CQ de <MYCALL> <MYCALL> pse K"),
    ("Answer", "<CALL> de <MYCALL> <MYCALL> K"),
    ("Report", "<CALL> de <MYCALL> ur RST <RST> <RST> loc <MYGRID> K"),
    ("Station", "Station here is ShackStack, loc <MYGRID>."),
    ("73", "<CALL> de <MYCALL> tnx 73 SK"),
];

/// Unknown or empty variables are errors, so nothing half-filled is sent.
pub fn expand(template: &str, values: &Values) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('>').ok_or("A '<' has no matching '>'.")? + open;
        let name = &rest[open + 1..close];
        let value = match name {
            "MYCALL" => values.mycall,
            "MYGRID" => values.mygrid,
            "CALL" => values.call,
            "RST" => values.rst,
            "SERIAL" => values.serial,
            "EXCH" => values.exchange,
            _ => return Err(format!("Unsupported macro <{name}>.")),
        };
        if value.trim().is_empty() {
            return Err(format!("<{name}> has no value yet."));
        }
        out.push_str(value.trim());
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_only_known_variables() {
        let v = Values {
            mycall: "N0AAA",
            mygrid: "AA00",
            call: "<EXEC>",
            rst: "",
            serial: "007",
            exchange: "007 MO",
        };
        assert_eq!(expand("<SERIAL>/<EXCH>", &v).unwrap(), "007/007 MO");
        assert_eq!(expand("de <MYCALL> <MYGRID>", &v).unwrap(), "de N0AAA AA00");
        // Values are never re-expanded.
        assert_eq!(expand("<CALL>", &v).unwrap(), "<EXEC>");
        assert!(expand("<EXEC>rm -rf /</EXEC>", &v).is_err());
        assert!(expand("<RST>", &v).is_err());
        assert!(expand("a < b", &v).is_err());
    }
}
