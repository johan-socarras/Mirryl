//! The one-click diagnostic report the mirror window offers when the mirror
//! cannot start.
//!
//! The person copies it and sends it, if they want to, by their own means: a
//! failure on a phone nobody here owns has to arrive described, because the
//! phone itself never will. Nothing in this module sends anything anywhere.
//!
//! What it carries is fixed and said at the top of the report: the phone's
//! make, model, chip and Android version, the Mirryl and engine versions, the
//! link, what the agent logged during this session and the end of the engine's
//! session log. What it must NOT carry is scrubbed here, before the text
//! leaves the engine: the phone's serial and transport name, IP addresses, the
//! alias the person gave the phone, the session token, and the names of
//! external displays (a TV can be called after its owner).
//!
//! The text is assembled from plain strings so the scrubbing can be checked
//! without a phone; `viewer.rs` gathers the pieces over adb.

/// Every value that identifies the person or the phone, replaced wherever it
/// appears, longest first so a serial inside a transport name goes as one.
pub struct Secrets {
    values: Vec<(String, &'static str)>,
}

impl Secrets {
    pub fn new() -> Self {
        Self { values: Vec::new() }
    }

    /// Adds a value to remove, shown as `label` instead. Blank or very short
    /// values are ignored: replacing "a" everywhere would wreck the report and
    /// protect nothing.
    pub fn add(&mut self, value: &str, label: &'static str) {
        let value = value.trim();
        if value.chars().count() >= 3 && !self.values.iter().any(|(known, _)| known == value) {
            self.values.push((value.to_owned(), label));
            self.values.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        }
    }

    pub fn scrub(&self, text: &str) -> String {
        let mut output = text.to_owned();
        for (value, label) in &self.values {
            output = output.replace(value.as_str(), label);
        }
        scrub_display_names(&scrub_ipv4(&output))
    }
}

/// Dotted-quad IPv4 addresses, with an optional port, become `<ip>`.
fn scrub_ipv4(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        let starts_word = index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'.');
        if starts_word && bytes[index].is_ascii_digit() {
            if let Some(length) = ipv4_length(&bytes[index..]) {
                output.push_str("<ip>");
                index += length;
                continue;
            }
        }
        // Copy one whole character, not one byte: the text is UTF-8.
        let character = text[index..].chars().next().unwrap_or(' ');
        output.push(character);
        index += character.len_utf8();
    }
    output
}

/// The length of an IPv4 address (and `:port`) at the start of `bytes`.
fn ipv4_length(bytes: &[u8]) -> Option<usize> {
    let mut index = 0;
    for part in 0..4 {
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() && index - start < 3 {
            index += 1;
        }
        if index == start {
            return None;
        }
        let number: u32 = std::str::from_utf8(&bytes[start..index]).ok()?.parse().ok()?;
        if number > 255 {
            return None;
        }
        if part < 3 {
            if index >= bytes.len() || bytes[index] != b'.' {
                return None;
            }
            index += 1;
        }
    }
    if index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
        return None;
    }
    if index + 1 < bytes.len() && bytes[index] == b':' && bytes[index + 1].is_ascii_digit() {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    Some(index)
}

/// In the agent's `displays (* = mirrored): …` line, every display name but
/// the built-in screen's becomes `'…'`. The type, size and state stay: they
/// are what tells a cover screen or a cast display apart.
fn scrub_display_names(text: &str) -> String {
    text.lines()
        .map(|line| {
            if !line.contains("displays (* = mirrored)") {
                return line.to_owned();
            }
            let mut output = String::with_capacity(line.len());
            let mut parts = line.split('\'');
            if let Some(first) = parts.next() {
                output.push_str(first);
            }
            let mut inside = true;
            for part in parts {
                output.push('\'');
                if inside && part != "Built-in Screen" {
                    output.push('…');
                } else {
                    output.push_str(part);
                }
                inside = !inside;
            }
            output
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What viewer.rs gathered; every field already plain text.
#[derive(Clone, Copy)]
pub struct Pieces<'a> {
    pub created: &'a str,
    pub app_version: &'a str,
    pub engine_version: &'a str,
    pub link: &'a str,
    pub reason: &'a str,
    pub phone: &'a str,
    pub agent_log: &'a str,
    pub session_log: &'a str,
}

/// The report as the person will paste it. Scrubbed as a whole, header
/// included, so nothing added later can slip past.
pub fn render(pieces: &Pieces, secrets: &Secrets) -> String {
    let text = format!(
        "Mirryl diagnostic report\n\
=========================\n\
Made by Mirryl on this PC when the mirror couldn't start. Nothing was sent: \
share it only if you want to. It contains the phone's make, model, chip and \
Android version, the Mirryl and engine versions, USB or Wi-Fi, what Mirryl's \
agent logged on the phone during this session and the end of the engine's \
session log. The phone's serial, IP addresses, the name you gave the phone \
and the names of external displays were removed.\n\n\
Created: {created}\n\
Mirryl: {app}\n\
Engine: {engine}\n\
Link: {link}\n\
What the window said: {reason}\n\n\
-- Phone --\n{phone}\n\n\
-- Agent log on the phone (this session) --\n{agent}\n\n\
-- Engine session log (last lines) --\n{session}\n",
        created = pieces.created,
        app = if pieces.app_version.is_empty() { "unknown" } else { pieces.app_version },
        engine = pieces.engine_version,
        link = pieces.link,
        reason = if pieces.reason.is_empty() { "(nothing)" } else { pieces.reason },
        phone = or_none(pieces.phone),
        agent = or_none(pieces.agent_log),
        session = or_none(pieces.session_log),
    );
    secrets.scrub(&text)
}

/// The most a report may weigh, in characters. A GitHub issue takes 65,536;
/// this leaves room for the person's own words around it.
pub const MAX_REPORT_CHARS: usize = 60_000;

/// [`render`], and if the result is too long to paste into an issue, again
/// with fewer lines of the engine's session log - the part that grows with
/// the length of the session - until it fits.
pub fn render_capped(pieces: &Pieces, secrets: &Secrets) -> String {
    let mut text = render(pieces, secrets);
    let mut keep = pieces.session_log.lines().count();
    while text.chars().count() > MAX_REPORT_CHARS && keep > 0 {
        keep /= 2;
        let shorter = last_lines(pieces.session_log, keep);
        text = render(&Pieces { session_log: &shorter, ..*pieces }, secrets);
    }
    if text.chars().count() > MAX_REPORT_CHARS {
        text = text.chars().take(MAX_REPORT_CHARS).collect();
    }
    text
}

/// Whether a line is periodic telemetry: the agents' " tick " every second
/// and the engine's per-second `snapshot` event.
fn is_periodic(line: &str) -> bool {
    line.contains(" tick ") || line.contains("\"event\":\"snapshot\"")
}

/// Periodic lines (see [`is_periodic`]) say little a fault needs beyond the
/// last `keep` of them; every other line stays, in order.
pub fn thin_ticks(lines: &[&str], keep: usize) -> String {
    let ticks = lines.iter().filter(|line| is_periodic(line)).count();
    let mut skip = ticks.saturating_sub(keep);
    lines
        .iter()
        .filter(|line| {
            if skip > 0 && is_periodic(line) {
                skip -= 1;
                return false;
            }
            true
        })
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

fn or_none(text: &str) -> &str {
    if text.trim().is_empty() {
        "(nothing)"
    } else {
        text.trim_end()
    }
}

/// A query-string value with its `%XX` escapes and `+` decoded; bytes that
/// do not make UTF-8 are replaced, never fatal. Capped at `limit` characters.
pub fn percent_decode(value: &str, limit: usize) -> String {
    fn hex(byte: u8) -> Option<u8> {
        (byte as char).to_digit(16).map(|digit| digit as u8)
    }
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'+' {
            output.push(b' ');
        } else if byte == b'%' && index + 2 < bytes.len() {
            match (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                (Some(high), Some(low)) => {
                    output.push(high * 16 + low);
                    index += 3;
                    continue;
                }
                _ => output.push(byte),
            }
        } else {
            output.push(byte);
        }
        index += 1;
    }
    String::from_utf8_lossy(&output).chars().take(limit).collect()
}

/// The last `count` lines of `text`.
pub fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

/// A UTC date and time from Unix seconds, for the report and its file name,
/// without a calendar crate: the civil-from-days conversion.
pub fn utc_from_unix(seconds: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day, (rest / 3_600) as u32, (rest % 3_600 / 60) as u32, (rest % 60) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> Secrets {
        let mut secrets = Secrets::new();
        secrets.add("adb-R5CX12ABCDE-62Sel0._adb-tls-connect._tcp", "<phone>");
        secrets.add("R5CX12ABCDE", "<serial>");
        secrets.add("192.168.0.24:41235", "<phone>");
        secrets.add("Johan's phone", "<name>");
        secrets.add("tok3nAbCdEf", "<session>");
        secrets.add("", "<nothing>");
        secrets
    }

    #[test]
    fn scrubs_serials_names_and_tokens() {
        let text = "serial adb-R5CX12ABCDE-62Sel0._adb-tls-connect._tcp hw R5CX12ABCDE \
                    alias Johan's phone tok3nAbCdEf start";
        let out = secrets().scrub(text);
        assert_eq!(out, "serial <phone> hw <serial> alias <name> <session> start");
    }

    #[test]
    fn scrubs_any_ipv4_with_or_without_port() {
        let out = secrets().scrub("a 10.0.0.7 b 192.168.1.50:5555 c 300.1.1.1 d 1.2.3 e v1.0.13 f 1.2.3.4.5");
        assert_eq!(out, "a <ip> b <ip> c 300.1.1.1 d 1.2.3 e v1.0.13 f 1.2.3.4.5");
    }

    #[test]
    fn scrubs_external_display_names_only() {
        let line = "x displays (* = mirrored): *0 'Built-in Screen' 1080x2400 type=1; 2 'Johan TV' 1920x1080 type=2";
        let out = secrets().scrub(line);
        assert_eq!(out, "x displays (* = mirrored): *0 'Built-in Screen' 1080x2400 type=1; 2 '…' 1920x1080 type=2");
        assert_eq!(secrets().scrub("it's 'quoted'"), "it's 'quoted'");
    }

    #[test]
    fn keeps_accents_and_symbols() {
        assert_eq!(secrets().scrub("Configuración › ñ — ok"), "Configuración › ñ — ok");
    }

    #[test]
    fn report_says_what_it_carries_and_is_scrubbed() {
        let pieces = Pieces {
            created: "2026-12-04 18:00:00 UTC",
            app_version: "1.0.14",
            engine_version: "0.1.30",
            link: "Wi-Fi",
            reason: "the encoder refused - phone R5CX12ABCDE",
            phone: "Brand: samsung",
            agent_log: "",
            session_log: "{\"serial\":\"192.168.0.24:41235\"}",
        };
        let out = render(&pieces, &secrets());
        assert!(out.starts_with("Mirryl diagnostic report"));
        assert!(out.contains("Nothing was sent"));
        assert!(out.contains("phone <serial>"));
        assert!(out.contains("{\"serial\":\"<phone>\"}"));
        assert!(out.contains("-- Agent log on the phone (this session) --\n(nothing)"));
        assert!(!out.contains("R5CX12ABCDE"));
        assert!(!out.contains("192.168"));
    }

    #[test]
    fn keeps_the_last_ticks_and_every_other_line() {
        let lines = ["a start", "x tick 1", "x tick 2", "b door", "x tick 3"];
        assert_eq!(thin_ticks(&lines, 2), "a start\nx tick 2\nb door\nx tick 3");
        assert_eq!(thin_ticks(&lines, 9), lines.join("\n"));
        let engine = ["{\"event\":\"snapshot\",\"a\":1}", "{\"event\":\"agent\"}", "{\"event\":\"snapshot\",\"a\":2}"];
        assert_eq!(thin_ticks(&engine, 1), "{\"event\":\"agent\"}\n{\"event\":\"snapshot\",\"a\":2}");
    }

    #[test]
    fn caps_a_long_report_by_trimming_the_session_log() {
        let long = "{\"event\":\"tick\"}\n".repeat(20_000);
        let pieces = Pieces {
            created: "now", app_version: "1", engine_version: "2", link: "USB", reason: "",
            phone: "Brand: x", agent_log: "door opened", session_log: &long,
        };
        let out = render_capped(&pieces, &Secrets::new());
        assert!(out.chars().count() <= MAX_REPORT_CHARS);
        assert!(out.contains("door opened"));
        assert!(out.contains("{\"event\":\"tick\"}"));
    }

    #[test]
    fn decodes_query_values() {
        assert_eq!(percent_decode("a%20b+c%C3%B1%", 100), "a b cñ%");
        assert_eq!(percent_decode("%zz%4", 100), "%zz%4");
        assert_eq!(percent_decode("abcdef", 3), "abc");
    }

    #[test]
    fn last_lines_and_dates() {
        assert_eq!(last_lines("a\nb\nc\n", 2), "b\nc");
        assert_eq!(last_lines("a", 5), "a");
        assert_eq!(utc_from_unix(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc_from_unix(1_764_892_800), (2025, 12, 5, 0, 0, 0));
        assert_eq!(utc_from_unix(1_709_164_800 + 3_723), (2024, 2, 29, 1, 2, 3));
    }
}
