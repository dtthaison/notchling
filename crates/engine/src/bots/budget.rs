pub const START_FIVE_HOUR: f64 = 0.60;
pub const START_WEEK: f64 = 0.70;
pub const BOT_WEEK_STOP: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub five_hour_share: f64,
    pub week_share: f64,
    pub bot_week_share: f64,
    pub resets_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    FiveHour,
    Week,
    BotShare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Go,
    Wait { why: Hold, resets_at: Option<i64> },
}

pub fn judge(reading: &Reading) -> Verdict {
    let wait = |why| Verdict::Wait {
        why,
        resets_at: reading.resets_at,
    };
    if reading.bot_week_share >= BOT_WEEK_STOP {
        wait(Hold::BotShare)
    } else if reading.week_share >= START_WEEK {
        wait(Hold::Week)
    } else if reading.five_hour_share >= START_FIVE_HOUR {
        wait(Hold::FiveHour)
    } else {
        Verdict::Go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(five: f64, week: f64, bot: f64) -> Reading {
        Reading {
            five_hour_share: five,
            week_share: week,
            bot_week_share: bot,
            resets_at: Some(9),
        }
    }

    #[test]
    fn starts_only_under_both_windows() {
        assert_eq!(judge(&at(0.59, 0.69, 0.0)), Verdict::Go);
        assert_eq!(
            judge(&at(0.60, 0.1, 0.0)),
            Verdict::Wait {
                why: Hold::FiveHour,
                resets_at: Some(9)
            }
        );
        assert_eq!(
            judge(&at(0.1, 0.70, 0.0)),
            Verdict::Wait {
                why: Hold::Week,
                resets_at: Some(9)
            }
        );
    }

    #[test]
    fn bots_stop_at_a_quarter_of_the_week() {
        assert_eq!(judge(&at(0.0, 0.2, 0.24)), Verdict::Go);
        assert_eq!(
            judge(&at(0.0, 0.2, 0.25)),
            Verdict::Wait {
                why: Hold::BotShare,
                resets_at: Some(9)
            }
        );
    }
}
