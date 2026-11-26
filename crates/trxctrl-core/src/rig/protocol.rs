//! Parser for the extended response protocol of rigctld (commands prefixed with `+`).
//!
//! ```text
//! +m              get_mode:
//!                 Mode: PKTUSB
//!                 Passband: 3000
//!                 RPRT 0
//!
//! +l RFPOWER      get_level: RFPOWER
//!                 0.500000
//!                 RPRT 0
//! ```

/// A parsed response.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Response {
    /// Echoed command name, e.g. `get_mode`.
    pub command: String,
    /// Value lines: `Key: value` gives `(Some(key), value)`, plain lines `(None, line)`.
    pub values: Vec<(Option<String>, String)>,
    /// Result code (`RPRT n`), 0 = ok.
    pub code: i32,
}

impl Response {
    /// Value of `Key: value`, case-insensitive.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(key)))
            .map(|(_, v)| v.as_str())
    }

    /// First value line regardless of key.
    pub fn first(&self) -> Option<&str> {
        self.values.first().map(|(_, v)| v.as_str())
    }

    /// All whitespace separated tokens of all value lines.
    pub fn tokens(&self) -> impl Iterator<Item = &str> {
        self.values.iter().flat_map(|(_, v)| v.split_whitespace())
    }
}

/// Parse the code of a `RPRT n` line.
pub fn parse_rprt(line: &str) -> Option<i32> {
    line.trim().strip_prefix("RPRT")?.trim().parse().ok()
}

/// Build a response from the lines received before the `RPRT` line.
pub fn parse_response(lines: &[String], code: i32) -> Response {
    let mut resp = Response { code, ..Response::default() };
    let mut iter = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).peekable();

    // Echo line: "get_mode:" or "set_freq: 14074000"
    if let Some(first) = iter.peek() {
        if let Some((cmd, _)) = first.split_once(':') {
            if !cmd.is_empty() && cmd.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()) {
                resp.command = cmd.to_string();
                iter.next();
            }
        }
    }
    for line in iter {
        match line.split_once(':') {
            Some((k, v)) if is_key(k) => resp.values.push((Some(k.trim().to_string()), v.trim().to_string())),
            _ => resp.values.push((None, line.to_string())),
        }
    }
    resp
}

fn is_key(k: &str) -> bool {
    let k = k.trim();
    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '_')
}

/// Text for Hamlib error codes (`enum rig_errcode_e`).
pub fn rprt_message(code: i32) -> &'static str {
    match code.unsigned_abs() {
        0 => "ok",
        1 => "invalid parameter",
        2 => "invalid configuration",
        3 => "out of memory",
        4 => "function not implemented",
        5 => "communication timed out (is the transceiver switched on?)",
        6 => "I/O error",
        7 => "internal Hamlib error",
        8 => "protocol error",
        9 => "command rejected by the rig",
        10 => "argument truncated",
        11 => "function not available",
        12 => "VFO not targetable",
        13 => "bus error",
        14 => "bus busy",
        15 => "invalid argument",
        16 => "invalid VFO",
        17 => "argument out of domain",
        18 => "function deprecated",
        19 => "security error",
        20 => "rig is not powered on",
        _ => "unknown error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn get_mode() {
        let r = parse_response(&lines("get_mode:\nMode: PKTUSB\nPassband: 3000"), 0);
        assert_eq!(r.command, "get_mode");
        assert_eq!(r.value("mode"), Some("PKTUSB"));
        assert_eq!(r.value("Passband"), Some("3000"));
    }

    #[test]
    fn get_level_plain_value() {
        let r = parse_response(&lines("get_level: RFPOWER\n0.500000"), 0);
        assert_eq!(r.command, "get_level");
        assert_eq!(r.first(), Some("0.500000"));
        assert_eq!(r.value("RFPOWER"), None);
    }

    #[test]
    fn level_list_with_blank_line() {
        let r = parse_response(&lines("get_level: ?\nPREAMP ATT SWR ALC \n\n"), 0);
        assert_eq!(r.tokens().collect::<Vec<_>>(), ["PREAMP", "ATT", "SWR", "ALC"]);
    }

    #[test]
    fn set_command_and_error() {
        let r = parse_response(&lines("set_freq: 14074000"), 0);
        assert_eq!(r.command, "set_freq");
        assert!(r.values.is_empty());
        assert_eq!(parse_rprt("RPRT -1"), Some(-1));
        assert_eq!(parse_rprt("RPRT 0"), Some(0));
        assert_eq!(parse_rprt("Mode: USB"), None);
        assert!(rprt_message(-5).contains("timed out"));
    }
}
