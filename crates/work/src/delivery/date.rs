pub const DAY: u64 = 86_400;

pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn day_number(epoch_s: u64) -> i64 {
    i64::try_from(epoch_s / DAY).unwrap_or(i64::MAX / 2)
}

fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

pub fn ymd(epoch_s: u64) -> String {
    let (year, month, day) = civil(day_number(epoch_s));
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn iso_week(epoch_s: u64) -> String {
    let days = day_number(epoch_s);
    let thursday = days - weekday(days) + 3;
    let (year, _, _) = civil(thursday);
    let week = (thursday - days_from_civil(year, 1, 1)) / 7 + 1;
    format!("{year:04}-W{week:02}")
}

pub fn week_start(epoch_s: u64) -> u64 {
    let days = day_number(epoch_s);
    let monday = (days - weekday(days)).max(0);
    u64::try_from(monday).unwrap_or(0) * DAY
}
