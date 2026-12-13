//! A printable QSL card as SVG, 140 x 90 mm (the usual postcard size).

#[derive(Debug, Clone, Default)]
pub struct Card {
    pub my_call: String,
    pub my_name: String,
    pub my_location: String,
    pub my_grid: String,
    pub their_call: String,
    /// `YYYY-MM-DD`
    pub date: String,
    /// `HH:MM` UTC
    pub time_utc: String,
    pub band: String,
    pub mode: String,
    pub report_sent: String,
    pub activation: String,
    pub message: String,
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Control characters are not allowed in XML.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub fn svg(card: &Card) -> String {
    let mut out = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="140mm" height="90mm" viewBox="0 0 140 90" font-family="sans-serif" fill="black">
<rect width="140" height="90" fill="white"/>
<rect x="3" y="3" width="134" height="84" fill="none" stroke="black" stroke-width="0.5"/>
"#,
    );
    let mut text = |x: u32, y: u32, size: f32, extra: &str, value: &str| {
        if !value.is_empty() {
            out.push_str(&format!(
                "<text x=\"{x}\" y=\"{y}\" font-size=\"{size}\"{extra}>{}</text>\n",
                escape(value)
            ));
        }
    };
    text(8, 18, 12.0, " font-weight=\"bold\"", &card.my_call);
    text(132, 11, 4.0, " text-anchor=\"end\"", &card.my_name);
    text(132, 17, 4.0, " text-anchor=\"end\"", &card.my_location);
    let grid = if card.my_grid.is_empty() { String::new() } else { format!("Grid {}", card.my_grid) };
    text(132, 23, 4.0, " text-anchor=\"end\"", &grid);
    text(8, 33, 4.5, "", &format!("Confirming our contact with {}", card.their_call));
    let columns = [
        (8, "Date", &card.date),
        (40, "UTC", &card.time_utc),
        (63, "Band", &card.band),
        (86, "Mode", &card.mode),
        (112, "RST sent", &card.report_sent),
    ];
    for (x, label, value) in columns {
        text(x, 44, 3.2, "", label);
        text(x, 52, 4.5, " font-weight=\"bold\"", value);
    }
    text(8, 64, 4.0, "", &card.activation);
    text(8, 72, 4.0, "", &card.message);
    text(132, 82, 4.0, " text-anchor=\"end\"", "73");
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_user_text() {
        let s = svg(&Card { my_call: "N0CALL".into(), message: "<script>&\u{1}".into(), ..Card::default() });
        assert!(s.contains("N0CALL</text>") && s.contains("&lt;script&gt;&amp; "));
        assert!(!s.contains("<script>"));
        assert!(s.ends_with("</svg>\n"));
    }
}
