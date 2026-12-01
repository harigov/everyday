//! Feedback material about where the person's time went: yesterday's and the
//! last week's screen time by application and category. The priorities they
//! stated are already in the digest; the model sets the two side by side --
//! the gap between what they said matters and where the hours went.

use std::fmt::Write as _;

use jatayu_core::Vault;
use jatayu_core::screentime::{ScreenCategory, ScreenQuery, ScreenReport};
use jiff::Zoned;

use super::one_line;

/// Applications and categories listed.
const APPS_SHOWN: usize = 5;
const CATEGORIES_SHOWN: usize = 3;
/// Days the average is taken over, ending yesterday.
const WEEK_DAYS: i64 = 7;
/// Longest an application's name is shown, in characters.
const NAME_CHARS: usize = 50;

/// The time block, as Markdown lines; empty when there is nothing. Blocking.
///
/// Screen time only: yesterday's minutes in the top applications and
/// categories, each beside its average over the seven days ending yesterday.
/// "Yesterday" is the day before the owner's day (see
/// [`jatayu_core::agent::proactive::owner_day`]), which is the last whole one
/// when the dream runs in the small hours.
pub fn material(vault: &Vault, now: &Zoned) -> String {
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), now.time_zone());
    let Ok(yesterday) = today.yesterday() else { return String::new() };
    let Ok(week_from) = yesterday.checked_sub(jiff::Span::new().days(WEEK_DAYS - 1)) else {
        return String::new();
    };
    let tz = vault.person_tz();
    let query = |from, to| ScreenQuery {
        from,
        to,
        tz: tz.clone(),
        devices: Vec::new(),
        category: None,
        item: None,
    };
    // A vault that does not keep screen time, or has none, says nothing.
    let (Ok(day), Ok(week)) = (
        vault.screen_report(&query(yesterday, yesterday)),
        vault.screen_report(&query(week_from, yesterday)),
    ) else {
        return String::new();
    };
    let categories = vault.screen_categories().unwrap_or_default();
    format(&day, &week, &categories)
}

fn minutes(secs: u64) -> u64 {
    (secs + 30) / 60
}

/// The week's daily average, in minutes.
fn per_day(secs: u64) -> u64 {
    minutes(secs / WEEK_DAYS as u64)
}

fn format(day: &ScreenReport, week: &ScreenReport, categories: &[ScreenCategory]) -> String {
    if day.total_secs < 60 {
        return String::new();
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Screen time yesterday: {} min in all (daily average over the last {WEEK_DAYS} days: {} \
         min).",
        minutes(day.total_secs),
        per_day(week.total_secs)
    );
    let mut apps = String::new();
    for item in day.items.iter().filter(|i| minutes(i.secs) > 0).take(APPS_SHOWN) {
        let usual = week.items.iter().find(|w| w.key == item.key).map_or(0, |w| w.secs);
        let _ = writeln!(
            apps,
            "- {}: {} min (usual {} min)",
            one_line(&item.name, NAME_CHARS),
            minutes(item.secs),
            per_day(usual)
        );
    }
    if !apps.is_empty() {
        out.push_str("Applications and sites:\n");
        out.push_str(&apps);
    }
    let mut cats = String::new();
    for total in day.categories.iter().filter(|c| minutes(c.secs) > 0).take(CATEGORIES_SHOWN) {
        let name = total
            .category
            .and_then(|id| categories.iter().find(|c| c.id == id))
            .map_or("Uncategorised", |c| c.name.as_str());
        let usual =
            week.categories.iter().find(|w| w.category == total.category).map_or(0, |w| w.secs);
        let _ = writeln!(
            cats,
            "- {}: {} min (usual {} min)",
            one_line(name, NAME_CHARS),
            minutes(total.secs),
            per_day(usual)
        );
    }
    if !cats.is_empty() {
        out.push_str("Categories:\n");
        out.push_str(&cats);
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::screentime::{CategoryTotal, ScreenItem, SpanKind};
    use jiff::civil::date;

    fn item(key: &str, name: &str, secs: u64) -> ScreenItem {
        ScreenItem {
            key: key.into(),
            kind: SpanKind::App,
            name: name.into(),
            category: None,
            suggested: false,
            secs,
            browser_rest: false,
            app_id: None,
        }
    }

    fn report(items: Vec<ScreenItem>) -> ScreenReport {
        let total = items.iter().map(|i| i.secs).sum();
        ScreenReport {
            from: date(2026, 11, 29),
            to: date(2026, 11, 29),
            total_secs: total,
            categories: vec![CategoryTotal { category: None, secs: total }],
            items,
            days: Vec::new(),
            hours: Vec::new(),
            devices: Vec::new(),
            previous_total_secs: 0,
        }
    }

    #[test]
    fn no_data_is_nothing() {
        let empty = report(Vec::new());
        assert_eq!(format(&empty, &empty, &[]), "");
    }

    #[test]
    fn yesterday_is_shown_beside_the_weekly_average() {
        let day = report(vec![item("a", "Slack", 90 * 60), item("b", "Editor", 30 * 60)]);
        let week = report(vec![item("a", "Slack", 7 * 30 * 60)]);
        let text = format(&day, &week, &[]);
        assert!(text.starts_with("Screen time yesterday: 120 min in all"), "{text}");
        assert!(text.contains("- Slack: 90 min (usual 30 min)"), "{text}");
        assert!(text.contains("- Editor: 30 min (usual 0 min)"), "{text}");
        assert!(text.contains("- Uncategorised: 120 min"), "{text}");
    }

    #[test]
    fn only_five_applications_are_listed() {
        let items: Vec<ScreenItem> =
            (0..8).map(|i| item(&format!("k{i}"), &format!("App{i}"), 600)).collect();
        let day = report(items);
        let text = format(&day, &day, &[]);
        assert_eq!(text.lines().filter(|l| l.starts_with("- App")).count(), APPS_SHOWN);
    }
}
