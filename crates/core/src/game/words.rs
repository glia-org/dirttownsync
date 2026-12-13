//! The game's own words and row format (spec §4.7, amendments: game row), and the play time
//! text (spec §2).

use chrono::{DateTime, Utc};
use dts_api::{GameRow, Language};

const NBSP: char = '\u{a0}';

/// `1 h 22 min`, `10 h 04 min`, `6 min`; non-breaking spaces.
pub fn play_time(ticks: u64) -> String {
    let minutes = ticks / 60 / 60;
    if minutes >= 60 {
        format!("{}{NBSP}h{NBSP}{:02}{NBSP}min", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}{NBSP}min")
    }
}

/// Whole MB (MiB, as the game's log counts them) rounded to nearest; `< 1 MB` below 1 MB.
pub fn size_text(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes < MB {
        format!("<{NBSP}1{NBSP}MB")
    } else {
        format!("{}{NBSP}MB", (bytes + MB / 2) / MB)
    }
}

pub fn saved_text(lang: Language, saved: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let secs = (now - saved).num_seconds().max(0);
    let min = secs / 60;
    let de = lang == Language::De;
    if min < 1 {
        return if de { "GERADE EBEN".into() } else { "JUST NOW".into() };
    }
    if min < 60 {
        return if de { format!("VOR {min} MIN") } else { format!("{min} MIN AGO") };
    }
    if secs < 24 * 3600 {
        let h = (secs + 1800) / 3600;
        return if de { format!("VOR {h} H") } else { format!("{h} H AGO") };
    }
    let d = secs / 86400;
    match (d, de) {
        (1, true) => "GESTERN".into(),
        (1, false) => "YESTERDAY".into(),
        (d, true) => format!("VOR {d} TAGEN"),
        (d, false) => format!("{d} DAYS AGO"),
    }
}

pub fn game_row(lang: Language, saved: DateTime<Utc>, now: DateTime<Utc>, size: u64, ticks: u64) -> GameRow {
    GameRow { saved: saved_text(lang, saved, now), size: size_text(size), play: play_time(ticks) }
}

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_DE: [&str; 12] = ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sep.", "Okt.", "Nov.", "Dez."];

/// "10 Dec" / "10. Dez." in local time.
pub fn day_month(lang: Language, t: DateTime<Utc>) -> String {
    use chrono::Datelike;
    let l = t.with_timezone(&chrono::Local);
    let m = l.month0() as usize;
    match lang {
        Language::En => format!("{} {}", l.day(), MONTHS_EN[m]),
        Language::De => format!("{}. {}", l.day(), MONTHS_DE[m]),
    }
}

/// Suggested name (spec §6.8, texts `common.started_d`): with no crew yet "<Site> · started <d>",
/// else "<Site> · <d>".
pub fn suggested_name(lang: Language, site_title: &str, first_save: DateTime<Utc>, has_crew: bool) -> String {
    // Day and time of day: several saves of one site are often started on the same day.
    let d = format!("{}, {}", day_month(lang, first_save), first_save.with_timezone(&chrono::Local).format("%H:%M"));
    match (has_crew, lang) {
        (true, _) => format!("{site_title} · {d}"),
        (false, Language::En) => format!("{site_title} · started {d}"),
        (false, Language::De) => format!("{site_title} · begonnen am {d}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn row_words() {
        let now = crate::util::parse_time("2026-12-13T12:00:00Z").unwrap();
        let de = Language::De;
        assert_eq!(saved_text(de, now - Duration::seconds(30), now), "GERADE EBEN");
        assert_eq!(saved_text(de, now - Duration::minutes(52), now), "VOR 52 MIN");
        assert_eq!(saved_text(de, now - Duration::minutes(11 * 60 + 10), now), "VOR 11 H");
        assert_eq!(saved_text(de, now - Duration::hours(30), now), "GESTERN");
        assert_eq!(saved_text(de, now - Duration::days(3), now), "VOR 3 TAGEN");
        assert_eq!(saved_text(Language::En, now - Duration::minutes(5), now), "5 MIN AGO");
        assert_eq!(size_text(649_987), "<\u{a0}1\u{a0}MB");
        assert_eq!(size_text(5_261_200), "5\u{a0}MB");
        assert_eq!(size_text(10_817_771), "10\u{a0}MB");
        assert_eq!(play_time(0), "0\u{a0}min");
        assert_eq!(play_time(6 * 3600), "6\u{a0}min");
        assert_eq!(play_time(82 * 3600), "1\u{a0}h\u{a0}22\u{a0}min");
        assert_eq!(play_time(604 * 3600), "10\u{a0}h\u{a0}04\u{a0}min");
    }
}
