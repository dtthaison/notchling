use crate::pages::clock::{civil_at, days_from_civil};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn clock_of(word: &str, next: Option<&str>) -> Option<(u32, u32)> {
    let (body, meridiem) = match word.strip_suffix("am") {
        Some(b) => (b, "am"),
        None => match word.strip_suffix("pm") {
            Some(b) => (b, "pm"),
            None => match next {
                Some(m @ ("am" | "pm")) => (word, m),
                _ => return None,
            },
        },
    };
    let (hour, minute) = match body.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (body.parse::<u32>().ok()?, 0),
    };
    if !(1..=12).contains(&hour) || minute > 59 {
        return None;
    }
    let hour = match (hour % 12, meridiem) {
        (h, "pm") => h + 12,
        (h, _) => h,
    };
    Some((hour, minute))
}

pub fn reset_secs(text: &str, reference: i64, offset: fn(f64) -> i64) -> Option<i64> {
    let lower = text.to_lowercase();
    let at = lower.find("resets ")?;
    let rest = lower[at + "resets ".len()..]
        .split('(')
        .next()
        .unwrap_or_default();
    let words: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || c == ',' || c == '·')
        .filter(|w| !w.is_empty())
        .collect();
    let (hour, minute) = words
        .iter()
        .enumerate()
        .find_map(|(i, w)| clock_of(w, words.get(i + 1).copied()))?;
    let local = offset(reference as f64);
    let today = civil_at(reference as f64, local);
    let named = words.iter().enumerate().find_map(|(i, w)| {
        let month = MONTHS.iter().position(|m| w.starts_with(m))? as i64 + 1;
        let day = words.get(i + 1)?.parse::<i64>().ok()?;
        (1..=31).contains(&day).then_some((month, day))
    });
    let from = |year: i64, month: i64, day: i64| {
        days_from_civil(year, month, day) * 86_400
            + i64::from(hour) * 3_600
            + i64::from(minute) * 60
            - local
    };
    let secs = match named {
        Some((month, day)) => {
            let this = from(today.year, month, day);
            if this >= reference {
                this
            } else {
                from(today.year + 1, month, day)
            }
        }
        None => {
            let this = from(today.year, i64::from(today.month), i64::from(today.day));
            if this >= reference {
                this
            } else {
                this + 86_400
            }
        }
    };
    Some(secs)
}

#[cfg(test)]
mod tests {
    use super::reset_secs;

    const UTC: fn(f64) -> i64 = |_| 0;
    const PLUS7: fn(f64) -> i64 = |_| 7 * 3_600;
    const NOON: i64 = 1_793_361_600;

    #[test]
    fn a_clock_after_now_is_today_and_before_now_is_tomorrow() {
        let text = "You've hit your session limit · resets 5pm";
        assert_eq!(reset_secs(text, NOON, UTC), Some(NOON + 5 * 3_600));
        let text = "You've hit your session limit · resets 9:30am (UTC)";
        assert_eq!(
            reset_secs(text, NOON, UTC),
            Some(NOON - 12 * 3_600 + 86_400 + 9 * 3_600 + 1_800)
        );
    }

    #[test]
    fn the_local_offset_is_applied() {
        let text = "resets 5pm";
        assert_eq!(
            reset_secs(text, NOON, PLUS7),
            Some(NOON - 12 * 3_600 + 17 * 3_600 - 7 * 3_600 + 86_400)
        );
    }

    #[test]
    fn a_named_day_is_used() {
        let text = "You've hit your weekly limit · resets Dec 2, 10am";
        let got = reset_secs(text, NOON, UTC).unwrap();
        assert_eq!((got - 10 * 3_600) % 86_400, 0);
        assert!(got > NOON);
    }

    #[test]
    fn rereview_a_reset_at_the_hit_time_does_not_roll_forward() {
        let midnight = super::days_from_civil(2026, 11, 29) * 86_400;
        let at = midnight + 17 * 3_600;
        assert_eq!(reset_secs("resets 5pm", at, UTC), Some(at));
        assert_eq!(reset_secs("resets Nov 29, 5pm", at, UTC), Some(at));
    }

    #[test]
    fn a_text_with_no_clock_has_no_time() {
        assert_eq!(reset_secs("You've hit your limit", NOON, UTC), None);
        assert_eq!(reset_secs("resets soon", NOON, UTC), None);
        assert_eq!(reset_secs("resets 13pm", NOON, UTC), None);
    }
}
