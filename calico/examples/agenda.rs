//! Prints the events of a month in the order they take place.
//!
//! ```sh
//! cargo run --example agenda -- calendar.ics 2026 1
//! ```

use std::{error::Error, process::ExitCode};

use calico::{
    Document, InstanceTime,
    component::{Calendar, Event},
    property::{Status, Summary},
    value::{self, Month, Utc, Year},
};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [path, year, month] = &args[..] else {
        eprintln!("usage: agenda <file> <year> <month>");
        return ExitCode::FAILURE;
    };
    match print_agenda(path, year, month) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_agenda(path: &str, year: &str, month: &str) -> Result<(), Box<dyn Error>> {
    let year = Year::new(year.parse()?)?;
    let month: usize = month.parse()?;
    let month = Month::iter()
        .nth(month.wrapping_sub(1))
        .ok_or("there is no such month")?;

    let source = std::fs::read(path)?;
    let document = Document::parse(&source)?;

    let mut entries = Vec::new();
    for calendar in document
        .components
        .iter()
        .filter_map(|component| component.view::<Calendar>())
    {
        let zones = calendar.time_zones();
        for series in calendar.series::<Event>() {
            let instances = match series.instances(|tz_id| zones.get(tz_id)) {
                Ok(instances) => instances,
                Err(error) => {
                    // One bad event is no reason not to show the others.
                    eprintln!("skipping an event: {error}");
                    continue;
                }
            };
            for instance in instances {
                // This matters for the order and the choice of month, but not for how times are shown.
                let start = instance.start.to_utc(&Utc);
                if (start.date.year(), start.date.month()) > (year, month) {
                    break;
                }
                let status = instance.component.get::<Status>().ok().flatten();
                let is_cancelled = status.is_some_and(|s| s.value == value::Status::Cancelled);
                if (start.date.year(), start.date.month()) == (year, month) && !is_cancelled {
                    entries.push((start, instance));
                }
            }
        }
    }
    entries.sort_by_key(|&(start, _)| start);

    for (_, instance) in entries {
        let start = match instance.start {
            InstanceTime::Date(date) => format!("{date}"),
            InstanceTime::Floating(local) => format!("{local}"),
            InstanceTime::Absolute { local, .. } => format!("{local}"),
        };
        let summary = instance.component.get::<Summary>()?;
        let summary = summary.map_or("(untitled)".into(), |summary| summary.value);
        println!("{start:<20} {summary}");
    }
    Ok(())
}
