use jiff::SpanRound;
use jiff::Timestamp;
use jiff::Unit;
use jiff::fmt::friendly::Designator;
use jiff::fmt::friendly::Direction;
use jiff::fmt::friendly::Spacing;
use jiff::fmt::friendly::SpanPrinter;
use jiff::tz::TimeZone;

/// How long before `now` something happened, in its largest unit, such as
/// `5 minutes ago`. A time after `now`, from a clock that ran ahead, is
/// `just now`. `None` when the span is out of jiff's range.
pub fn ago(then: Timestamp, now: Timestamp) -> Option<String> {
    let then = then.min(now).to_zoned_datetime(TimeZone::UTC);
    let now = now.to_zoned_datetime(TimeZone::UTC);
    let span = then.since((Unit::Year, &now)).ok()?;

    let unit = if span.get_years() != 0 {
        Unit::Year
    } else if span.get_months() != 0 {
        Unit::Month
    } else if span.get_days() != 0 {
        Unit::Day
    } else if span.get_hours() != 0 {
        Unit::Hour
    } else if span.get_minutes() != 0 {
        Unit::Minute
    } else if span.get_seconds() != 0 {
        Unit::Second
    } else {
        return Some("just now".to_owned());
    };

    // Rounding to the largest unit can carry into the next one up, so that
    // 59 minutes and 40 seconds is an hour.
    let rounded = span.round(SpanRound::new().largest(Unit::Year).smallest(unit).relative(&now)).ok()?;
    let printer =
        SpanPrinter::new().designator(Designator::Verbose).spacing(Spacing::BetweenUnitsAndDesignators).direction(Direction::Suffix);

    Some(printer.span_to_string(&rounded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_elapsed_time() {
        let now: Timestamp = "2026-12-17T03:35:00Z".parse().unwrap();
        let times = [
            "2026-12-17T03:35:00Z",
            "2026-12-17T03:35:30Z",
            "2026-12-17T03:34:59Z",
            "2026-12-17T03:34:15Z",
            "2026-12-17T03:30:00Z",
            "2026-12-17T02:35:20Z",
            "2026-12-17T01:50:00Z",
            "2026-12-16T03:40:00Z",
            "2026-12-15T19:01:39Z",
            "2026-11-17T03:35:00Z",
            "2025-06-01T00:00:00Z",
        ];

        let lines: Vec<String> = times
            .iter()
            .map(|time| {
                let then: Timestamp = time.parse().unwrap();
                format!("{time} -> {:?}", ago(then, now))
            })
            .collect();

        insta::assert_snapshot!(lines.join("\n"));
    }
}
