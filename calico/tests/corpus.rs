//! Tests against real-world calendars, which are fetched by `just fetch-ics-fixtures`.

use calico::{
    Component, Document, Property,
    component::{self, ComponentKind},
    property::{self, Codec, ManyIn, OnceIn},
    value::Name as NameToken,
};

/// Splits a source into its logical lines, independently of the implementation.
fn logical_lines(source: &[u8]) -> Vec<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    let source = source.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(source);
    for line in source.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match (line, lines.last_mut()) {
            ([b' ' | b'\t', rest @ ..], Some(last)) => last.extend(rest),
            _ => lines.push(line.to_vec()),
        }
    }
    // Whitespace around component names is not kept.
    for line in &mut lines {
        if line.starts_with(b"BEGIN:") || line.starts_with(b"END:") {
            *line = line.trim_ascii_end().to_vec();
        }
    }
    lines.retain(|line| !line.is_empty());
    lines.sort();
    lines
}

fn sources() -> Vec<(String, Vec<u8>)> {
    fn visit(dir: &std::path::Path, sources: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).expect("fixtures have been fetched") {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, sources);
            } else if path.extension().is_some_and(|e| e == "ics") {
                let name = path.file_name().unwrap().display().to_string();
                sources.push((name, std::fs::read(path).unwrap()));
            }
        }
    }

    let mut sources = Vec::new();
    visit(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures").as_ref(),
        &mut sources,
    );
    sources.sort();
    sources
}

#[test]
#[ignore]
fn every_line_is_accounted_for() {
    let sources = sources();
    let (mut rejected, mut skipped) = (0, 0);
    for (name, source) in &sources {
        let document = match Document::parse(source) {
            Ok(document) => document,
            Err(error) => {
                eprintln!("REJECTED {name}: {error}");
                rejected += 1;
                continue;
            }
        };

        let mut accounted = logical_lines(&document.to_bytes());
        for line in &document.skipped {
            eprintln!(
                "SKIPPED  {name}: line {}: {}",
                line.source_line, line.reason
            );
            accounted.push(line.content.to_vec());
            skipped += 1;
        }
        accounted.sort();
        assert!(accounted == logical_lines(source), "{name}");
    }
    eprintln!(
        "{} files, {rejected} rejected, {skipped} lines skipped",
        sources.len()
    );
}

#[derive(Default)]
struct Report {
    read: usize,
    imprecise: usize,
    errors: Vec<String>,
}

impl Report {
    fn once<C: ComponentKind, P: OnceIn<C>>(&mut self, component: &Component<'_>)
    where
        for<'t> <P::Codec as Codec>::Value<'t>: std::fmt::Debug,
    {
        let Some(view) = component.view::<C>() else {
            return;
        };
        match view.get::<P>() {
            Ok(None) => {}
            Ok(Some(reading)) => {
                let mut copy = Component::new(NameToken::new(C::NAME).unwrap());
                copy.view_mut::<C>().unwrap().set::<P>(&reading.value);
                let copied = copy.view::<C>().unwrap().get::<P>().unwrap().unwrap();
                self.check(reading.property, &reading.value, &copied.value);
            }
            Err(error) => self.errors.push(error.to_string()),
        }
    }

    fn many<C: ComponentKind, P: ManyIn<C>>(&mut self, component: &Component<'_>)
    where
        for<'t> <P::Codec as Codec>::Value<'t>: std::fmt::Debug,
    {
        for reading in component
            .view::<C>()
            .into_iter()
            .flat_map(|view| view.get_all::<P>())
        {
            match reading {
                Ok(reading) => {
                    let mut copy = Component::new(NameToken::new(C::NAME).unwrap());
                    copy.view_mut::<C>().unwrap().push::<P>(&reading.value);
                    let copied = copy
                        .view::<C>()
                        .unwrap()
                        .get_all::<P>()
                        .next()
                        .unwrap()
                        .unwrap();
                    self.check(reading.property, &reading.value, &copied.value);
                }
                Err(error) => self.errors.push(error.to_string()),
            }
        }
    }

    /// Values should be unchanged by writing and then reading them.
    fn check(
        &mut self,
        source: &Property<'_>,
        original: &impl std::fmt::Debug,
        copy: &impl std::fmt::Debug,
    ) {
        // Weeks may not be combined with other units, so they are written as days.
        let is_mixed_duration = source.raw_value().starts_with(b"-P1W6D");
        if !is_mixed_duration {
            assert_eq!(format!("{original:?}"), format!("{copy:?}"), "{source:?}");
        }
        self.read += 1;
    }

    fn timestamp<C: ComponentKind, P: OnceIn<C, Codec = property::Timestamp>>(
        &mut self,
        component: &Component<'_>,
    ) {
        if let Some(view) = component.view::<C>()
            && view.get::<P>().is_err()
            && view.get_lenient::<P>().is_ok()
        {
            self.imprecise += 1;
        }
    }

    fn component(&mut self, component: &Component<'_>) {
        macro_rules! timestamps {
            ($($kind:ident: $($property:ident),+;)+) => {$($(
                self.timestamp::<component::$kind, property::$property>(component);
            )+)+};
        }
        macro_rules! contents {
            ($($kind:ident {
                once: $($once:ident),+; $(many: $($many:ident),+;)?
            })+) => {$(
                $(self.once::<component::$kind, property::$once>(component);)+
                $($(self.many::<component::$kind, property::$many>(component);)+)?
            )+};
        }

        timestamps! {
            Calendar: LastModified;
            Event: Created, DtStamp, LastModified;
            Todo: Completed, Created, DtStamp, LastModified;
            Journal: Created, DtStamp, LastModified;
            FreeBusy: DtStamp;
            TimeZone: LastModified;
            Alarm: Acknowledged;
        }
        contents! {
            Calendar {
                once: CalScale, Color, LastModified, Method, ProdId, RefreshInterval, Source, Uid, Url,
                    Version;
                many: Name, Categories, Description, Image;
            }
            Event {
                once: Class, Color, Created, Description, DtEnd, DtStamp, DtStart, Duration, Geo,
                    LastModified, Location, Organizer, Priority, RecurrenceId, Sequence, Status, Summary,
                    Transp, Uid, Url;
                many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
                    RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
            }
            Todo {
                once: Class, Color, Completed, Created, Description, DtStamp, DtStart, Due, Duration, Geo,
                    LastModified, Location, Organizer, PercentComplete, Priority, RecurrenceId, Sequence,
                    Status, Summary, Uid, Url;
                many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
                    RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
            }
            Journal {
                once: Class, Color, Created, DtStamp, DtStart, LastModified, Organizer, RecurrenceId,
                    Sequence, Status, Summary, Uid, Url;
                many: Attach, Attendee, Categories, Comment, Contact, Description, ExDate, ExRule, Image,
                    RDate, RRule, RelatedTo, RequestStatus, StructuredData, StyledDescription;
            }
            FreeBusy {
                once: Contact, DtEnd, DtStamp, DtStart, Organizer, Uid, Url;
                many: Attendee, Comment, FreeBusy, RequestStatus, StructuredData, StyledDescription;
            }
            TimeZone {
                once: LastModified, TzId, TzUrl;
            }
            Standard {
                once: DtStart, TzOffsetFrom, TzOffsetTo;
                many: Comment, RDate, RRule, TzName;
            }
            Daylight {
                once: DtStart, TzOffsetFrom, TzOffsetTo;
                many: Comment, RDate, RRule, TzName;
            }
            Alarm {
                once: Acknowledged, Action, Description, Duration, Proximity, Repeat, Summary, Trigger,
                    Uid;
                many: Attach, Attendee, RelatedTo;
            }
            Participant {
                once: CalendarAddress, Created, Description, DtStamp, Geo, LastModified, ParticipantType,
                    Priority, Sequence, Status, Summary, Uid, Url;
                many: Attach, Categories, Comment, Contact, Location, RelatedTo, RequestStatus, Resources,
                    StructuredData, StyledDescription;
            }
            Location {
                once: Name, Description, Geo, LocationType, Uid, Url;
                many: StructuredData;
            }
            Resource {
                once: Name, Description, Geo, ResourceType, Uid;
                many: StructuredData;
            }
        }
        component.components.iter().for_each(|c| self.component(c));
    }
}

#[test]
#[ignore]
fn values_survive_being_written() {
    let mut report = Report::default();
    for (name, source) in sources() {
        let Ok(document) = Document::parse(&source) else {
            continue;
        };
        let known = report.errors.len();
        document.components.iter().for_each(|c| report.component(c));
        for error in &report.errors[known..] {
            eprintln!("ERROR    {name}: {error}");
        }
    }
    eprintln!(
        "{} properties read, {} errors of which {} are imprecise timestamps",
        report.read,
        report.errors.len(),
        report.imprecise,
    );
}
