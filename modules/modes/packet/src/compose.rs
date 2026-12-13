//! What the operator types, turned into a frame; and APRS acknowledgements.

use crate::ax25::{self, Aprs, Frame};
use shackstack_domain::module::ModuleError;

/// Destination address of our own APRS messages: APZ is the range the APRS
/// specification leaves for experimental software.
const TOCALL: &str = "APZSSK";

fn error(text: &str) -> ModuleError {
    ModuleError(text.into())
}

/// Accepts `SOURCE>DEST[,PATH]:information`, or an APRS message as
/// `SOURCE[>DEST,PATH] @ADDRESSEE text`, optionally ending in `{number` to ask
/// for an acknowledgement. `path` applies to a message that names none.
pub fn compose(input: &str, path: &[&str]) -> Result<Frame, ModuleError> {
    const FORM: &str = "Write SOURCE>DEST,PATH:information, or SOURCE @CALL message.";
    let message = input
        .split_once(" @")
        .filter(|(header, _)| !header.contains(':'))
        .map(|(header, rest)| (header.trim(), rest));
    let (header, info) = match message {
        Some((header, rest)) => {
            let (to, text) = rest.split_once(' ').ok_or_else(|| error(FORM))?;
            let to = to.to_ascii_uppercase();
            if to.is_empty() || to.len() > 9 || !to.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return Err(error("The addressee is at most 9 letters, digits and hyphens."));
            }
            let (body, number) = match text.rsplit_once('{') {
                Some((body, n)) => (body, Some(n)),
                None => (text, None),
            };
            if number
                .is_some_and(|n| n.is_empty() || n.len() > 5 || !n.bytes().all(|b| b.is_ascii_alphanumeric()))
            {
                return Err(error("A message number is 1 to 5 letters or digits."));
            }
            if body.chars().count() > 67
                || body.contains(['|', '~', '{'])
                || body.chars().any(char::is_control)
            {
                return Err(error("An APRS message is at most 67 characters, without | ~ or {."));
            }
            (header, format!(":{to:<9}:{text}"))
        }
        None => {
            let (header, info) = input.split_once(':').ok_or_else(|| error(FORM))?;
            (header, info.to_string())
        }
    };
    let (source, destination, mut hops) = match header.split_once('>') {
        Some((source, rest)) => {
            let mut hops = rest.split(',').map(|s| s.trim().to_ascii_uppercase());
            let destination = hops.next().ok_or_else(|| error(FORM))?;
            (source, destination, hops.collect::<Vec<_>>())
        }
        None if message.is_some() => (header, TOCALL.to_string(), Vec::new()),
        None => return Err(error(FORM)),
    };
    if message.is_some() && !header.contains('>') {
        hops = path.iter().map(|p| p.to_string()).collect();
    }
    let frame = Frame {
        source: source.trim().to_ascii_uppercase(),
        destination,
        path: hops,
        info: info.into_bytes(),
    };
    if frame.info.len() > 256 || frame.path.len() > 8 {
        return Err(error("At most 256 bytes and 8 path entries."));
    }
    Ok(frame)
}

/// The line that acknowledges `received`, when it is a numbered message to
/// `my_call`. It is only text: nothing is sent until the operator transmits it.
pub fn acknowledgement(received: &Frame, my_call: &str) -> Option<String> {
    match ax25::aprs(&received.info)? {
        Aprs::Message { to, id: Some(id), .. } if to.eq_ignore_ascii_case(my_call) => {
            Some(format!("{} @{} ack{id}", my_call.to_ascii_uppercase(), received.source))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_their_acknowledgements_are_composed() {
        let frame = compose("n0call @n0aaa-7 see you at 9 {12", &["WIDE1-1"]).unwrap();
        assert_eq!(ax25::monitor(&frame), "N0CALL>APZSSK,WIDE1-1::N0AAA-7  :see you at 9 {12");
        let ack = acknowledgement(&frame, "n0aaa-7").unwrap();
        assert_eq!(ack, "N0AAA-7 @N0CALL ack12");
        let ack = compose(&ack, &[]).unwrap();
        assert_eq!(ax25::aprs(&ack.info), Some(Aprs::Ack { to: "N0CALL".into(), id: "12".into() }));
        assert!(acknowledgement(&frame, "N0CALL").is_none());

        let routed = compose("N0CALL>APRS,WIDE2-1 @N0AAA hi", &["WIDE1-1"]).unwrap();
        assert_eq!(ax25::monitor(&routed), "N0CALL>APRS,WIDE2-1::N0AAA    :hi");
        // The raw form is unchanged, also when its text contains " @".
        let raw = compose("N0CALL>APRS:status @ home", &["WIDE1-1"]).unwrap();
        assert_eq!(ax25::monitor(&raw), "N0CALL>APRS:status @ home");
        assert!(compose("N0CALL @TOOLONGCALL hi", &[]).is_err());
        assert!(compose(&format!("N0CALL @N0AAA {}", "x".repeat(68)), &[]).is_err());
        assert!(compose("no colon here", &[]).is_err());
    }
}
