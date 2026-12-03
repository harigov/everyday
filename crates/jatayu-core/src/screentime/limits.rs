//! Checking and tidying the website limits a person sets in Screen time,
//! before the vault keeps them. What a limit *means* is on [`SiteLimit`];
//! the browser extension enforces it (`extensions/browser/limits.js`).
//!
//! Every save of [`super::ScreenTimeSettings`] goes through
//! [`clean_limits`], so what a collector is handed is always in the shape
//! the extension expects: hosts lower case and bare, weekdays sorted, times
//! `HH:MM`, and nothing that contradicts itself (sessions without a length,
//! a cooldown without sessions, a limit that limits nothing).

use super::SiteLimit;
use crate::{Error, Result};
use std::collections::HashSet;

/// The most limits one vault keeps.
pub const MAX_LIMITS: usize = 50;
/// The most sites one limit covers.
pub const MAX_SITES: usize = 50;
/// The longest id, in characters.
pub const MAX_ID: usize = 64;
/// The longest name, in characters.
pub const MAX_LIMIT_NAME: usize = 80;
/// Minutes in a day: the most any of the minute fields may say.
pub const MINUTES_IN_DAY: u32 = 24 * 60;
/// The most sessions a day.
pub const MAX_SESSIONS: u32 = 100;

/// A site as a person might type it -- `https://www.YouTube.com/watch?v=1`,
/// `*.reddit.com`, `news.ycombinator.com:443` -- as the bare, lower-case
/// host a limit keeps (`youtube.com`, `reddit.com`,
/// `news.ycombinator.com`). `None` for something that is not a host: empty,
/// spaces inside, characters a host cannot have, no dot (other than
/// `localhost`), or not ASCII (a browser shows an international name in its
/// `xn--` form, and that is what has to be typed).
pub fn clean_site(raw: &str) -> Option<String> {
    let raw = raw.trim();
    // Not ASCII: refused before lower-casing, which could turn one
    // international letter into something that looks fine.
    if raw.is_empty() || !raw.is_ascii() || raw.chars().any(|c| c.is_ascii_whitespace()) {
        return None;
    }
    let mut host = raw.to_ascii_lowercase();
    if let Some((_, rest)) = host.split_once("://") {
        host = rest.to_string();
    } else if let Some(rest) = host.strip_prefix("//") {
        host = rest.to_string();
    }
    // The address ends where the path, query or fragment begins; a login
    // (`user@host`) is not part of the host.
    let end = host.find(['/', '?', '#']).unwrap_or(host.len());
    host.truncate(end);
    if let Some((_, rest)) = host.rsplit_once('@') {
        host = rest.to_string();
    }
    // A port is digits after the last colon; anything else with a colon
    // (an IPv6 address, say) is not a host a limit can name.
    if let Some((name, port)) = host.rsplit_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        host = name.to_string();
    }
    let mut host = host.trim_matches('.');
    host = host.strip_prefix("*.").unwrap_or(host).trim_start_matches('.');
    // `www.` is the same site, but `www.com` is a host in its own right.
    if let Some(rest) = host.strip_prefix("www.")
        && rest.contains('.')
    {
        host = rest;
    }
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    if host != "localhost" && !host.contains('.') {
        return None;
    }
    let label_ok = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    host.split('.').all(label_ok).then(|| host.to_string())
}

/// `limits` checked and tidied, or the first thing wrong with them, said so
/// a person can fix it (`Error::Invalid`).
///
/// Tidied: names and ids trimmed; each site through [`clean_site`] and
/// repeats dropped; weekdays sorted with repeats dropped; times as `HH:MM`
/// (`9:05` is accepted and kept as `09:05`, because a person types it that
/// way and the extension compares the text).
/// Refused: more than [`MAX_LIMITS`] limits; an id that is empty, too long,
/// not `[A-Za-z0-9_-]` or used twice; a name past [`MAX_LIMIT_NAME`]; no
/// sites, more than [`MAX_SITES`], or one [`clean_site`] cannot read; a
/// minute field past [`MINUTES_IN_DAY`]; a session length of 0; sessions a
/// day of 0 or past [`MAX_SESSIONS`], or without a session length; a
/// cooldown without a session length; a weekday outside 1 to 7; only one of
/// the two window times, one that is not a time, or the same time twice;
/// and a limit with neither daily minutes nor a session length, which would
/// limit nothing.
pub fn clean_limits(limits: &[SiteLimit]) -> Result<Vec<SiteLimit>> {
    if limits.len() > MAX_LIMITS {
        return Err(invalid(format!("there can be at most {MAX_LIMITS} website limits")));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(limits.len());
    for (index, limit) in limits.iter().enumerate() {
        let id = limit.id.trim();
        // How the limit is called in a message: by name when it has one.
        let name = limit.name.trim();
        let which = if name.is_empty() {
            format!("Limit {}", index + 1)
        } else {
            format!("The limit \"{name}\"")
        };
        if id.is_empty()
            || id.chars().count() > MAX_ID
            || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(invalid(format!(
                "{which} has an id that is empty, too long, or uses something other than \
                 letters, digits, - and _"
            )));
        }
        if !seen.insert(id.to_string()) {
            return Err(invalid(format!(
                "{which} repeats the id \"{id}\", which another limit has"
            )));
        }
        if name.chars().count() > MAX_LIMIT_NAME {
            return Err(invalid(format!(
                "{which} has a name over {MAX_LIMIT_NAME} characters; shorten it"
            )));
        }

        if limit.sites.is_empty() {
            return Err(invalid(format!("{which} has no websites; add at least one")));
        }
        if limit.sites.len() > MAX_SITES {
            return Err(invalid(format!("{which} has more than {MAX_SITES} websites")));
        }
        let mut sites: Vec<String> = Vec::new();
        for raw in &limit.sites {
            let site = clean_site(raw).ok_or_else(|| {
                invalid(format!(
                    "{which} lists \"{}\", which is not a website address such as youtube.com",
                    raw.trim()
                ))
            })?;
            if !sites.contains(&site) {
                sites.push(site);
            }
        }

        for (what, value) in [
            ("daily minutes", limit.daily_minutes),
            ("session minutes", limit.session_minutes),
            ("cooldown minutes", limit.cooldown_minutes),
        ] {
            if value.is_some_and(|m| m > MINUTES_IN_DAY) {
                return Err(invalid(format!(
                    "{which} has {what} over {MINUTES_IN_DAY}, which is more than a day"
                )));
            }
        }
        if limit.session_minutes == Some(0) {
            return Err(invalid(format!("{which} has a session length of 0 minutes")));
        }
        if let Some(n) = limit.sessions_per_day
            && (n == 0 || n > MAX_SESSIONS)
        {
            return Err(invalid(format!(
                "{which} allows {n} sessions a day; use 1 to {MAX_SESSIONS}"
            )));
        }
        if limit.session_minutes.is_none()
            && (limit.sessions_per_day.is_some() || limit.cooldown_minutes.is_some())
        {
            return Err(invalid(format!(
                "{which} sets sessions a day or a cooldown but no session length; set how long \
                 a session lasts"
            )));
        }
        if limit.daily_minutes.is_none() && limit.session_minutes.is_none() {
            return Err(invalid(format!(
                "{which} limits nothing; set daily minutes or a session length"
            )));
        }

        if limit.days.iter().any(|d| !(1..=7).contains(d)) {
            return Err(invalid(format!("{which} has a weekday outside 1 (Monday) to 7 (Sunday)")));
        }
        let mut days = limit.days.clone();
        days.sort_unstable();
        days.dedup();

        let (window_start, window_end) = match (&limit.window_start, &limit.window_end) {
            (None, None) => (None, None),
            (Some(start), Some(end)) => {
                let read = |t: &str, which_end: &str| {
                    clean_time(t).ok_or_else(|| {
                        invalid(format!(
                            "{which} has a {which_end} time \"{}\" that is not a time such as 09:00",
                            t.trim()
                        ))
                    })
                };
                let start = read(start, "start")?;
                let end = read(end, "end")?;
                if start == end {
                    return Err(invalid(format!(
                        "{which} starts and ends its hours at the same time, {start}"
                    )));
                }
                (Some(start), Some(end))
            }
            _ => {
                return Err(invalid(format!(
                    "{which} has only one of a start and an end time; set both or neither"
                )));
            }
        };

        out.push(SiteLimit {
            id: id.to_string(),
            name: name.to_string(),
            sites,
            enabled: limit.enabled,
            daily_minutes: limit.daily_minutes,
            session_minutes: limit.session_minutes,
            sessions_per_day: limit.sessions_per_day,
            cooldown_minutes: limit.cooldown_minutes,
            days,
            window_start,
            window_end,
        });
    }
    Ok(out)
}

fn invalid(message: String) -> Error {
    Error::Invalid(message)
}

/// `H:MM` or `HH:MM`, 24-hour, as `HH:MM`.
fn clean_time(raw: &str) -> Option<String> {
    let (h, m) = raw.trim().split_once(':')?;
    let digits = |s: &str, max_len: usize| {
        !s.is_empty() && s.len() <= max_len && s.bytes().all(|b| b.is_ascii_digit())
    };
    if !digits(h, 2) || m.len() != 2 || !digits(m, 2) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(id: &str) -> SiteLimit {
        SiteLimit {
            id: id.into(),
            name: String::new(),
            sites: vec!["youtube.com".into()],
            enabled: true,
            daily_minutes: Some(30),
            session_minutes: None,
            sessions_per_day: None,
            cooldown_minutes: None,
            days: vec![],
            window_start: None,
            window_end: None,
        }
    }

    fn refused(l: SiteLimit) -> String {
        match clean_limits(&[l]) {
            Err(Error::Invalid(m)) => m,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_site_is_tidied_to_its_bare_host() {
        for (raw, want) in [
            ("https://www.YouTube.com/watch?v=1", "youtube.com"),
            ("*.reddit.com", "reddit.com"),
            (".reddit.com", "reddit.com"),
            ("news.ycombinator.com:443", "news.ycombinator.com"),
            ("http://example.com:8080/a/b#c", "example.com"),
            ("example.com.", "example.com"),
            ("EXAMPLE.COM", "example.com"),
            ("  www.example.com  ", "example.com"),
            ("//m.example.com/x", "m.example.com"),
            ("https://user:pw@example.com/", "example.com"),
            ("example.com?q=1", "example.com"),
            ("localhost", "localhost"),
            ("http://localhost:3000/", "localhost"),
            ("www.com", "www.com"),
            ("xn--bcher-kva.example", "xn--bcher-kva.example"),
            ("127.0.0.1", "127.0.0.1"),
        ] {
            assert_eq!(clean_site(raw).as_deref(), Some(want), "{raw}");
        }
    }

    #[test]
    fn something_that_is_not_a_host_is_none() {
        for raw in [
            "",
            "   ",
            "youtube",
            "you tube.com",
            "exa_mple.com",
            "-bad.com",
            "bad-.com",
            "a..com",
            "bücher.example",
            "https://",
            "[::1]",
            "example.com:abc",
            "example.com:",
            "exa!mple.com",
        ] {
            assert_eq!(clean_site(raw), None, "{raw:?}");
        }
        assert_eq!(clean_site(&format!("{}.com", "a".repeat(64))), None);
        assert_eq!(clean_site(&format!("{}.com", "a.".repeat(130))), None);
    }

    #[test]
    fn a_good_limit_is_tidied_and_kept() {
        let mut l = limit("  social ");
        l.name = "  Social ".into();
        l.sites =
            vec!["https://www.YouTube.com/".into(), "*.reddit.com".into(), "youtube.com".into()];
        l.days = vec![5, 1, 3, 1];
        l.window_start = Some("9:05".into());
        l.window_end = Some("17:00".into());
        let out = clean_limits(&[l]).unwrap();
        assert_eq!(out.len(), 1);
        let got = &out[0];
        assert_eq!(got.id, "social");
        assert_eq!(got.name, "Social");
        assert_eq!(got.sites, ["youtube.com", "reddit.com"]);
        assert_eq!(got.days, [1, 3, 5]);
        assert_eq!(got.window_start.as_deref(), Some("09:05"));
        assert_eq!(got.window_end.as_deref(), Some("17:00"));
        assert_eq!(got.daily_minutes, Some(30));
    }

    #[test]
    fn tidying_twice_changes_nothing() {
        let mut l = limit("a");
        l.session_minutes = Some(15);
        l.sessions_per_day = Some(3);
        l.cooldown_minutes = Some(30);
        l.days = vec![7, 6];
        l.window_start = Some("22:00".into());
        l.window_end = Some("6:00".into());
        let once = clean_limits(&[l]).unwrap();
        assert_eq!(clean_limits(&once).unwrap(), once);
        assert_eq!(once[0].window_end.as_deref(), Some("06:00"), "over midnight is fine");
    }

    #[test]
    fn no_limits_is_fine_and_disabled_ones_are_kept() {
        assert_eq!(clean_limits(&[]).unwrap(), vec![]);
        let mut l = limit("a");
        l.enabled = false;
        assert!(!clean_limits(&[l]).unwrap()[0].enabled);
    }

    #[test]
    fn zero_daily_minutes_blocks_outright_and_is_accepted() {
        let mut l = limit("a");
        l.daily_minutes = Some(0);
        assert_eq!(clean_limits(&[l]).unwrap()[0].daily_minutes, Some(0));
        let mut l = limit("a");
        l.daily_minutes = Some(MINUTES_IN_DAY);
        assert!(clean_limits(&[l]).is_ok());
    }

    #[test]
    fn ids_must_be_plain_and_unique() {
        for id in ["", "   ", "has space", "ünï", "a/b", &"x".repeat(MAX_ID + 1)] {
            assert!(refused(limit(id)).contains("id"), "{id:?}");
        }
        assert!(clean_limits(&[limit(&"x".repeat(MAX_ID))]).is_ok());
        assert!(clean_limits(&[limit("A_b-9")]).is_ok());
        let err = match clean_limits(&[limit("a"), limit("b"), limit(" a ")]) {
            Err(Error::Invalid(m)) => m,
            other => panic!("{other:?}"),
        };
        assert!(err.contains("repeats the id"), "{err}");
    }

    #[test]
    fn the_counts_are_capped() {
        let many: Vec<SiteLimit> = (0..=MAX_LIMITS).map(|i| limit(&format!("l{i}"))).collect();
        assert!(matches!(clean_limits(&many), Err(Error::Invalid(m)) if m.contains("at most")));
        assert!(clean_limits(&many[..MAX_LIMITS]).is_ok());

        let mut l = limit("a");
        l.sites = (0..=MAX_SITES).map(|i| format!("site{i}.com")).collect();
        assert!(refused(l.clone()).contains("more than"));
        l.sites.pop();
        assert!(clean_limits(&[l]).is_ok());

        let mut l = limit("a");
        l.name = "n".repeat(MAX_LIMIT_NAME + 1);
        assert!(refused(l).contains("name"));
        let mut l = limit("a");
        l.name = "n".repeat(MAX_LIMIT_NAME);
        assert!(clean_limits(&[l]).is_ok());
    }

    #[test]
    fn sites_must_be_there_and_be_hosts() {
        let mut l = limit("a");
        l.sites = vec![];
        assert!(refused(l).contains("no websites"));
        let mut l = limit("a");
        l.sites = vec!["fine.com".into(), "not a site".into()];
        let m = refused(l);
        assert!(m.contains("not a site"), "{m}");
        let mut l = limit("a");
        l.sites = vec!["   ".into()];
        assert!(refused(l).contains("not a website"));
    }

    #[test]
    fn minutes_are_bounded() {
        let mut l = limit("a");
        l.daily_minutes = Some(MINUTES_IN_DAY + 1);
        assert!(refused(l).contains("daily minutes"));
        let mut l = limit("a");
        l.session_minutes = Some(MINUTES_IN_DAY + 1);
        assert!(refused(l).contains("session minutes"));
        let mut l = limit("a");
        l.session_minutes = Some(10);
        l.cooldown_minutes = Some(MINUTES_IN_DAY + 1);
        assert!(refused(l).contains("cooldown"));
        let mut l = limit("a");
        l.session_minutes = Some(0);
        assert!(refused(l).contains("session length of 0"));
    }

    #[test]
    fn sessions_need_a_length() {
        let mut l = limit("a");
        l.sessions_per_day = Some(3);
        assert!(refused(l).contains("no session length"));
        let mut l = limit("a");
        l.cooldown_minutes = Some(5);
        assert!(refused(l).contains("no session length"));

        let mut l = limit("a");
        l.session_minutes = Some(15);
        l.sessions_per_day = Some(0);
        assert!(refused(l.clone()).contains("sessions a day"));
        l.sessions_per_day = Some(MAX_SESSIONS + 1);
        assert!(refused(l.clone()).contains("sessions a day"));
        l.sessions_per_day = Some(MAX_SESSIONS);
        assert!(clean_limits(&[l]).is_ok());
    }

    #[test]
    fn a_limit_that_limits_nothing_is_refused() {
        let mut l = limit("a");
        l.daily_minutes = None;
        assert!(refused(l).contains("limits nothing"));
        let mut l = limit("a");
        l.daily_minutes = None;
        l.session_minutes = Some(10);
        assert!(clean_limits(&[l]).is_ok());
    }

    #[test]
    fn weekdays_are_one_to_seven() {
        for bad in [0u8, 8, 255] {
            let mut l = limit("a");
            l.days = vec![1, bad];
            assert!(refused(l).contains("weekday"), "{bad}");
        }
        let mut l = limit("a");
        l.days = vec![7, 1, 7, 2];
        assert_eq!(clean_limits(&[l]).unwrap()[0].days, [1, 2, 7]);
    }

    #[test]
    fn the_hours_come_as_a_pair_of_real_times() {
        let with = |s: Option<&str>, e: Option<&str>| {
            let mut l = limit("a");
            l.window_start = s.map(Into::into);
            l.window_end = e.map(Into::into);
            l
        };
        assert!(refused(with(Some("09:00"), None)).contains("only one"));
        assert!(refused(with(None, Some("09:00"))).contains("only one"));
        for bad in
            ["", "9", "24:00", "12:60", "ab:cd", "9:5", "009:00", "09:000", "-1:00", "9:00pm"]
        {
            let m = refused(with(Some(bad), Some("17:00")));
            assert!(m.contains("start time"), "{bad}: {m}");
            let m = refused(with(Some("08:00"), Some(bad)));
            assert!(m.contains("end time"), "{bad}: {m}");
        }
        assert!(refused(with(Some("09:00"), Some("9:00"))).contains("same time"));
        let ok = clean_limits(&[with(Some(" 0:00"), Some("23:59 "))]).unwrap();
        assert_eq!(ok[0].window_start.as_deref(), Some("00:00"));
        assert_eq!(ok[0].window_end.as_deref(), Some("23:59"));
        assert_eq!(clean_limits(&[with(None, None)]).unwrap()[0].window_start, None);
    }

    #[test]
    fn a_refusal_names_the_limit() {
        let mut l = limit("a");
        l.name = "Social".into();
        l.daily_minutes = None;
        assert!(refused(l).contains("\"Social\""));
        let mut l = limit("a");
        l.daily_minutes = None;
        assert!(refused(l).starts_with("Limit 1 "));
    }
}
