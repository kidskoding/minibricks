//! Reads common cron schedules out in words. Anything less common is shown
//! as the cron itself, which is still exact.

pub fn describe(schedule: &str) -> Option<String> {
    let fields: Vec<&str> = schedule.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = fields[..] else {
        return None;
    };
    if month != "*" {
        return None;
    }
    let every = |field: &str| field.strip_prefix("*/").and_then(number);

    if (hour, day, weekday) == ("*", "*", "*") {
        if minute == "*" {
            return Some("Every minute".into());
        }
        if let Some(n) = every(minute) {
            return Some(format!("Every {n} minutes"));
        }
        return number(minute).map(|m| format!("Every hour at :{m:02}"));
    }

    let m = number(minute)?;
    if (day, weekday) == ("*", "*")
        && let Some(n) = every(hour)
    {
        return Some(format!("Every {n} hours at :{m:02}"));
    }
    let at = format!("{:02}:{m:02} UTC", number(hour)?);
    match (day, weekday) {
        ("*", "*") => Some(format!("Daily at {at}")),
        ("*", "1-5") => Some(format!("Weekdays at {at}")),
        ("*", weekday) => Some(format!("{} at {at}", days(weekday)?)),
        (day, "*") => Some(format!("Monthly on day {} at {at}", number(day)?)),
        _ => None,
    }
}

fn number(field: &str) -> Option<u32> {
    field.parse().ok()
}

/// A day of the week, or a list of them like `1,3,5`.
fn days(field: &str) -> Option<String> {
    const NAMES: [&str; 7] = [
        "Sundays",
        "Mondays",
        "Tuesdays",
        "Wednesdays",
        "Thursdays",
        "Fridays",
        "Saturdays",
    ];
    let names = field
        .split(',')
        .map(|day| match day {
            "7" => Some(NAMES[0]),
            day => NAMES.get(number(day)? as usize).copied(),
        })
        .collect::<Option<Vec<_>>>()?;
    Some(match names.as_slice() {
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        [] => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn reads_common_schedules() {
        let cases = [
            ("* * * * *", "Every minute"),
            ("*/30 * * * *", "Every 30 minutes"),
            ("15 * * * *", "Every hour at :15"),
            ("0 */6 * * *", "Every 6 hours at :00"),
            ("0 2 * * *", "Daily at 02:00 UTC"),
            ("30 9 * * 1-5", "Weekdays at 09:30 UTC"),
            ("0 3 * * 1", "Mondays at 03:00 UTC"),
            (
                "0 3 * * 1,3,5",
                "Mondays, Wednesdays and Fridays at 03:00 UTC",
            ),
            ("0 0 1 * *", "Monthly on day 1 at 00:00 UTC"),
        ];
        for (schedule, words) in cases {
            assert_eq!(describe(schedule).as_deref(), Some(words), "{schedule}");
        }
    }

    #[test]
    fn leaves_the_rest_as_cron() {
        for schedule in ["0 2 * 6 *", "0 9-17 * * *", "0 2 1 * 1", "@daily"] {
            assert_eq!(describe(schedule), None, "{schedule}");
        }
    }
}
