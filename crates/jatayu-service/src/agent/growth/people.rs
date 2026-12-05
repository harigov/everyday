//! Feedback material about the people in the person's life: who on their
//! Contacts shelf is past the catch-up their circle asks for, and who they
//! write to often whose mail has gone quiet -- drift, never a verdict on a
//! relationship.

use std::fmt::Write as _;

use jatayu_core::Vault;
use jatayu_core::keepintouch::PersonDue;
use jiff::Zoned;

use super::one_line;

/// People listed.
const SHOWN: usize = 8;
/// Longest a name or circle is shown, in characters.
const NAME_CHARS: usize = 60;

/// The people block, as Markdown lines; empty when there is nothing, or when
/// keeping in touch is off. Blocking.
///
/// Who is overdue is [`Vault::people_due`]'s own answer -- the frequency each
/// person's circle asks for, their last catch-up, and the cards set aside
/// left out -- so this never has a second opinion on it. Only the dates are
/// shown: what a catch-up's note says may have come from the journal, which
/// is its own source.
pub fn material(vault: &Vault, now: &Zoned) -> String {
    let on = vault.keep_in_touch().map(|k| k.settings.enabled).unwrap_or(false);
    if !on {
        return String::new();
    }
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), now.time_zone());
    let due = vault.people_due(today, &vault.person_tz()).unwrap_or_default();
    format(&due)
}

/// The block for `people` as [`Vault::people_due`] ranks them, most overdue
/// first: those past their time, at most [`SHOWN`].
fn format(people: &[PersonDue]) -> String {
    let late: Vec<&PersonDue> = people.iter().filter(|p| p.days_over > 0).collect();
    if late.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "Past the catch-up their circle asks for (a gap, not a verdict; some people are happily \
         quiet):\n",
    );
    for p in late.iter().take(SHOWN) {
        let _ = writeln!(out, "- {}", line(p));
    }
    if late.len() > SHOWN {
        let _ = writeln!(out, "- and {} more", late.len() - SHOWN);
    }
    out.trim_end().to_string()
}

fn line(p: &PersonDue) -> String {
    let circle = p.circle.trim();
    let name = one_line(&p.name, NAME_CHARS);
    let who =
        if circle.is_empty() { name } else { format!("{name} ({})", one_line(circle, NAME_CHARS)) };
    let since = match p.last_contact {
        Some(_) => format!("{} days since the last catch-up", p.days_since),
        None => format!("no catch-up logged in the {} days since the card was made", p.days_since),
    };
    format!("{who}: {since}; asks for one every {} days", p.every_days)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::ItemId;
    use jiff::civil::date;

    fn due(name: &str, days_since: i64, every: u32, seen: bool) -> PersonDue {
        PersonDue {
            item_id: ItemId::new(),
            name: name.into(),
            circle: "Close".into(),
            every_days: every,
            last_contact: seen.then(|| date(2026, 10, 1)),
            last_via: None,
            last_note: "private".into(),
            last_source: None,
            days_since,
            days_over: days_since - i64::from(every),
        }
    }

    #[test]
    fn nobody_late_is_nothing() {
        assert_eq!(format(&[]), "");
        assert_eq!(format(&[due("Alma", 10, 30, true)]), "");
    }

    #[test]
    fn only_those_past_their_time_are_listed_without_notes() {
        let text = format(&[due("Rafa", 61, 30, true), due("Alma", 10, 30, true)]);
        assert!(text.contains(
            "- Rafa (Close): 61 days since the last catch-up; asks for one every 30 days"
        ));
        assert!(!text.contains("Alma"));
        assert!(!text.contains("private"), "a catch-up's note is not shown");
    }

    #[test]
    fn a_card_never_caught_up_says_so() {
        let text = format(&[due("Meena", 45, 30, false)]);
        assert!(text.contains("no catch-up logged in the 45 days since the card was made"));
    }

    #[test]
    fn the_list_stops_at_eight() {
        let many: Vec<PersonDue> = (0..11).map(|i| due(&format!("P{i}"), 90, 30, true)).collect();
        let text = format(&many);
        assert_eq!(text.lines().filter(|l| l.starts_with("- P")).count(), SHOWN);
        assert!(text.ends_with("- and 3 more"));
    }
}
