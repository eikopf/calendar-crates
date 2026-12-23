//! Tests for the guarantees of `calico::tree`.

use std::borrow::Cow;

use calico::{
    date,
    model::{
        primitive::{
            self as prim, DateTime, DateTimeOrDate, Duration as DurationValue, ExDateSeq,
            ExactDuration, ParticipationStatus, RDateSeq, Sign, SignedDuration,
            StructuredDataValue, StyledDescriptionValue, TimeFormat, Token, TriggerValue, Utc,
        },
        string::{Name as NameToken, Uid as UidStr},
    },
    time,
    tree::{
        Component, Document, LineError, ReadErrorKind, SkipReason, StructureErrorKind,
        component::{self, Alarm, Calendar, ComponentKind, Event, Todo},
        param::{CommonName, PartStat, TzId},
        property::{self, *},
    },
};
use proptest::{collection::vec, prelude::*};

fn event_source(lines: &str) -> Vec<u8> {
    format!("BEGIN:VEVENT\r\n{lines}END:VEVENT\r\n").into_bytes()
}

fn new_event() -> Component<'static> {
    Component::new(NameToken::new("VEVENT").unwrap())
}

/// Serializes a component and checks that it is read back unchanged.
fn reparse(component: Component<'_>) -> Component<'static> {
    let mut bytes = Vec::new();
    component.write_to(&mut bytes);
    let document = Document::parse(&bytes).unwrap();
    assert_eq!(document.skipped, []);
    assert_eq!(document.components, [component]);
    document.components.into_iter().next().unwrap().into_owned()
}

// ============================================================================
// Parsing
// ============================================================================

#[test]
fn unknown_components_and_properties_are_preserved() {
    let source = "BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\nUID:a\r\nX-A_B;P=1:\\q;,\r\n\
                  BEGIN:AVAILABLE\r\nSUMMARY:x\r\nSUMMARY:y\r\nEND:AVAILABLE\r\n\
                  END:VAVAILABILITY\r\nEND:VCALENDAR\r\n";
    let document = Document::parse(source.as_bytes()).unwrap();
    assert_eq!(document.to_bytes(), source.as_bytes());
}

#[test]
fn line_endings_and_folds_may_be_mixed() {
    let crlf = event_source("SUMMARY;X-P=1:abc\r\nUID:1\r\n");
    let mixed = b"\xEF\xBB\xBF\nBEGIN:VEVENT\nSUM\r\n MARY\n ;X-P=1\n\t:a\r\n bc\r\n\r\nUID\n :1\nEND:VEVENT";
    let (crlf, mixed) = (
        Document::parse(&crlf).unwrap(),
        Document::parse(mixed).unwrap(),
    );
    assert_eq!(crlf, mixed);
    let event = mixed.components[0].view::<Event>().unwrap();
    assert_eq!(event.get::<Summary>().unwrap().unwrap().value, "abc");
}

#[test]
fn unplaceable_lines_are_reported() {
    let document = Document::parse(b"X:1\nBEGIN:A\nno colon\n\n=:\nEND:A\n").unwrap();
    let skipped: Vec<_> = document
        .skipped
        .iter()
        .map(|line| (line.source_line.get(), &*line.content, line.reason))
        .collect();
    assert_eq!(
        skipped,
        [
            (1, &b"X:1"[..], SkipReason::OutsideComponent),
            (
                3,
                b"no colon",
                SkipReason::Malformed(LineError::InvalidName)
            ),
            (5, b"=:", SkipReason::Malformed(LineError::InvalidName)),
        ]
    );
}

#[test]
fn improper_nesting_is_an_error() {
    let error = |source: &str| {
        let error = Document::parse(source.as_bytes()).unwrap_err();
        (error.source_line.get(), error.kind)
    };
    let name = |s: &str| s.to_owned();

    assert_eq!(
        error("END:A\n"),
        (1, StructureErrorKind::UnexpectedEnd { found: name("A") })
    );
    assert_eq!(
        error("BEGIN:A\nBEGIN:B\nEND:A\n"),
        (
            3,
            StructureErrorKind::MismatchedEnd {
                expected: name("B"),
                found: name("A")
            }
        )
    );
    assert_eq!(
        error("BEGIN:A\nX:1\n"),
        (1, StructureErrorKind::Unterminated { name: name("A") })
    );
    assert_eq!(
        error(&"BEGIN:A\n".repeat(100_000)).1,
        StructureErrorKind::TooDeep
    );
}

// ============================================================================
// Reading
// ============================================================================

#[test]
fn errors_are_confined_to_one_property() {
    let source = event_source("DTSTAMP:20200101T000000\r\nDTSTART:20200230\r\nSUMMARY:ok\r\n");
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();

    let dtstamp = event.get::<DtStamp>().unwrap_err();
    assert_eq!(dtstamp.kind, ReadErrorKind::Syntax { offset: 15 });
    assert_eq!(
        dtstamp.to_string(),
        "line 2: invalid DTSTAMP: unexpected input at byte 15 of the value"
    );
    assert_eq!(
        event.get::<DtStart>().unwrap_err().kind,
        ReadErrorKind::OutOfRange
    );
    assert_eq!(event.get::<Summary>().unwrap().unwrap().value, "ok");
    assert_eq!(event.get::<Location>().unwrap(), None);
}

#[test]
fn encoding_errors_are_confined_to_one_property() {
    let mut source = b"BEGIN:VEVENT\r\nSUMMARY:caf\xE9\r\nLOCATION:here\r\n".to_vec();
    // A fold may fall within a character.
    source.extend(b"DESCRIPTION:caf\xC3\r\n \xA9\r\nEND:VEVENT\r\n");
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();

    let error = event.get::<Summary>().unwrap_err();
    assert!(matches!(error.kind, ReadErrorKind::Encoding(_)));
    assert_eq!(event.get::<Location>().unwrap().unwrap().value, "here");
    assert_eq!(event.get::<Description>().unwrap().unwrap().value, "café");
    assert!(document.to_bytes().windows(4).any(|w| w == b"caf\xE9"));
}

#[test]
fn unambiguous_deviations_are_accepted() {
    let source = event_source(
        "DTSTART:20200101\r\nDTEND;VALUE=DATE:20200102T000000Z\r\nSUMMARY:a;b,c\\d\r\n\
         EXDATE:20200101,20200102\r\nATTENDEE;PARTSTAT=\"accepted\":mailto:a@b.c\r\n",
    );
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();

    assert!(event.get::<DtStart>().unwrap().unwrap().value.is_date());
    assert!(event.get::<DtEnd>().unwrap().unwrap().value.is_date_time());
    assert_eq!(event.get::<Summary>().unwrap().unwrap().value, "a;b,c\\d");
    assert!(event.get_all::<ExDate>().all(|exdate| exdate.is_ok()));
    let attendee = event.get_all::<Attendee>().next().unwrap().unwrap();
    assert_eq!(
        attendee.property.param::<PartStat>(),
        Some(Token::Known(ParticipationStatus::Accepted))
    );
}

#[test]
fn imprecise_timestamps_can_be_read_leniently() {
    let source = event_source(
        "DTSTAMP:20200101T090000\r\nCREATED;TZID=Europe/Zurich:20200101T090000\r\n\
         LAST-MODIFIED:20200101T090000Z\r\n",
    );
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();

    assert!(event.get::<DtStamp>().is_err());
    let dtstamp = event.get_lenient::<DtStamp>().unwrap().unwrap();
    assert_eq!(dtstamp.value.marker, TimeFormat::Local);
    assert_eq!(dtstamp.property.param::<TzId>(), None);

    assert!(event.get::<Created>().is_err());
    let created = event.get_lenient::<Created>().unwrap().unwrap();
    assert_eq!(created.value.marker, TimeFormat::Local);
    assert_eq!(created.property.param::<TzId>().unwrap(), "Europe/Zurich");

    assert!(event.get::<LastModified>().is_ok());
    let modified = event.get_lenient::<LastModified>().unwrap().unwrap();
    assert_eq!(modified.value.marker, TimeFormat::Utc);
}

#[test]
fn lenient_reads_still_reject_garbage() {
    let source = event_source("DTSTAMP:20200101\r\nCREATED:20201301T000000\r\n");
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();
    assert!(event.get_lenient::<DtStamp>().is_err());
    assert!(event.get_lenient::<Created>().is_err());
}

#[test]
fn children_are_selected_by_kind() {
    let source =
        b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nBEGIN:VALARM\nTRIGGER:-PT5M\nEND:VALARM\nEND:VEVENT\n\
                   BEGIN:VTODO\nEND:VTODO\nEND:VCALENDAR\n";
    let document = Document::parse(source).unwrap();
    let calendar = document.components[0].view::<Calendar>().unwrap();
    let event = calendar.children::<Event>().next().unwrap();
    let alarm = event.children::<Alarm>().next().unwrap();
    let trigger = alarm.get::<Trigger>().unwrap().unwrap().value;
    assert!(matches!(trigger, TriggerValue::Duration(_)));
    assert_eq!(calendar.children::<Event>().count(), 1);
    assert_eq!(calendar.children::<Todo>().count(), 1);
}

#[test]
fn plain_text_is_borrowed() {
    let source = event_source("SUMMARY:plain\r\nDESCRIPTION:fol\r\n ded\r\nUID:1\r\n");
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();

    let is_borrowed = |s: &Cow<'_, str>| matches!(s, Cow::Borrowed(_));
    assert!(is_borrowed(&event.get::<Summary>().unwrap().unwrap().value));
    assert!(matches!(
        event.get::<Uid>().unwrap().unwrap().value,
        Cow::Borrowed(_)
    ));
    assert!(!is_borrowed(
        &event.get::<Description>().unwrap().unwrap().value
    ));
}

#[test]
fn separators_in_quoted_parameters_are_ignored() {
    let source = event_source(
        "ATTENDEE;CN=\"a;b:c,d\";X=1,\"2,3\":mailto:x\r\nORGANIZER;CN=\"a:mailto:y\r\n",
    );
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();

    let attendee = event.get_all::<Attendee>().next().unwrap().unwrap();
    assert_eq!(attendee.value.as_str(), "mailto:x");
    assert_eq!(attendee.property.param::<CommonName>().unwrap(), "a;b:c,d");
    let x = attendee
        .property
        .params()
        .find(|p| p.is_named("x"))
        .unwrap();
    assert_eq!(
        x.values().map(Result::unwrap).collect::<Vec<_>>(),
        ["1", "2,3"]
    );
    // An unbalanced quote does not hide the value.
    assert_eq!(
        event.get::<Organizer>().unwrap().unwrap().value.as_str(),
        "mailto:y"
    );
}

// ============================================================================
// Writing
// ============================================================================

#[test]
fn set_replaces_in_place() {
    let source =
        event_source("UID:1\r\nDTSTART;TZID=X:20200101T000000\r\nX-A:b\r\nDTSTART:20200101\r\n");
    let mut event = Document::parse(&source).unwrap().components.remove(0);

    let mut view = event.view_mut::<Event>().unwrap();
    view.set::<DtStart>(&DateTimeOrDate::Date(date!(2021;2;3)));

    let mut bytes = Vec::new();
    event.write_to(&mut bytes);
    assert_eq!(
        bytes,
        event_source("UID:1\r\nDTSTART;VALUE=DATE:20210203\r\nX-A:b\r\n")
    );
}

/// Values are written with the parameters their type requires, and read back unchanged.
#[test]
fn value_types_are_declared_when_required() {
    fn check<C, P>(value: <P::Codec as Codec>::Value<'static>, expected: &str)
    where
        C: ComponentKind,
        P: OnceIn<C>,
        for<'t> <P::Codec as Codec>::Value<'t>: std::fmt::Debug,
    {
        let mut component = Component::new(NameToken::new(C::NAME).unwrap());
        component.view_mut::<C>().unwrap().set::<P>(&value);
        let (value, component) = (format!("{value:?}"), reparse(component));
        assert_eq!(
            format!("{:?}", component.properties[0]),
            format!("Property({expected:?})")
        );
        let reading = component
            .view::<C>()
            .unwrap()
            .get::<P>()
            .unwrap()
            .unwrap()
            .value;
        assert_eq!(format!("{reading:?}"), value);
    }

    // These are repeatable everywhere, but `check` sets a single occurrence.
    enum Probe {}
    impl ComponentKind for Probe {
        const NAME: &'static str = "X-PROBE";
    }
    macro_rules! probe {
        ($($kind:ident is $base:ident;)+) => {$(
            enum $kind {}
            impl PropertyKind for $kind {
                const NAME: &'static str = $base::NAME;
                const EXPLICIT_VALUE_TYPE: Option<&'static str> = $base::EXPLICIT_VALUE_TYPE;
                type Codec = <$base as PropertyKind>::Codec;
            }
            impl OnceIn<Probe> for $kind {}
        )+};
    }
    probe! {
        PAttach is Attach; PImage is Image; PData is StructuredData;
        PStyled is StyledDescription; PRDate is RDate; PExDate is ExDate;
    }

    let source = event_source("URL:Basso\r\n");
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();
    let sound = || Cow::Owned(event.get::<Url>().unwrap().unwrap().value.into_owned());
    let uri = || calendar_types::string::Uri::new("a:b").unwrap().into();
    let utc = || DateTime {
        date: date!(2020;1;2),
        time: time!(3;4;5),
        marker: Utc,
    };
    let duration = || SignedDuration {
        sign: Sign::Pos,
        duration: DurationValue::Exact(ExactDuration {
            hours: 0,
            minutes: 5,
            seconds: 0,
            frac: None,
        }),
    };

    check::<Probe, PAttach>(Attachment::Uri(sound()), "ATTACH:Basso");
    check::<Probe, PAttach>(
        Attachment::Binary(b"hi".to_vec()),
        "ATTACH;ENCODING=BASE64;VALUE=BINARY:aGk=",
    );
    check::<Probe, PImage>(Attachment::Uri(sound()), "IMAGE;VALUE=URI:Basso");
    check::<Probe, PImage>(
        Attachment::Binary(b"hi".to_vec()),
        "IMAGE;ENCODING=BASE64;VALUE=BINARY:aGk=",
    );

    check::<Probe, PData>(
        StructuredDataValue::Text("a,b".into()),
        "STRUCTURED-DATA;VALUE=TEXT:a\\,b",
    );
    check::<Probe, PData>(
        StructuredDataValue::Uri(uri()),
        "STRUCTURED-DATA;VALUE=URI:a:b",
    );
    check::<Probe, PStyled>(
        StyledDescriptionValue::Iana {
            value_type: "X-Y".into(),
            value: "z".into(),
        },
        "STYLED-DESCRIPTION;VALUE=X-Y:z",
    );
    check::<Probe, PRDate>(
        RDateSeq::Date(vec![date!(2020;1;2)]),
        "RDATE;VALUE=DATE:20200102",
    );
    check::<Probe, PExDate>(
        ExDateSeq::Date(vec![date!(2020;1;2)]),
        "EXDATE;VALUE=DATE:20200102",
    );
    check::<Alarm, Trigger>(
        TriggerValue::DateTime(utc()),
        "TRIGGER;VALUE=DATE-TIME:20200102T030405Z",
    );
    check::<Alarm, Trigger>(TriggerValue::Duration(duration()), "TRIGGER:PT5M");
    check::<Calendar, RefreshInterval>(duration(), "REFRESH-INTERVAL;VALUE=DURATION:PT5M");
    check::<Calendar, Version>(prim::Version::V2_0, "VERSION:2.0");
    check::<Todo, Completed>(utc(), "COMPLETED:20200102T030405Z");
}

/// Text in which every character with a special meaning is common.
fn any_text() -> impl Strategy<Value = String> {
    prop_oneof!["[ab\r\n\t\"^,;:=\\\\é ]{0,200}", any::<String>()]
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

    /// Arbitrary input never panics, and whatever is accepted survives being written.
    #[test]
    fn arbitrary_input_round_trips(lines in vec(
        prop_oneof![
            Just(b"BEGIN:A".to_vec()),
            Just(b"END:A".to_vec()),
            vec(prop::sample::select(b"AB:;,=\"\\^ \t\r\n\xC3\xA9\x00".to_vec()), 0..200),
            vec(any::<u8>(), 0..200).prop_map(|v| [b"N;P=".to_vec(), v].concat()),
        ],
        0..12,
    )) {
        let source = [b"BEGIN:R".to_vec(), lines.join(&b"\r\n"[..]), b"END:R".to_vec()].join(&b"\n"[..]);
        if let Ok(document) = Document::parse(&source) {
            let written = document.to_bytes();
            let reparsed = Document::parse(&written).unwrap();
            prop_assert_eq!(&reparsed.components, &document.components);
            prop_assert_eq!(reparsed.skipped, []);
        }
    }

    /// Written lines are at most 75 octets, and folding respects character boundaries.
    #[test]
    fn written_lines_are_well_formed(text in "\\PC{0,300}") {
        let mut event = new_event();
        event.view_mut::<Event>().unwrap().set::<Summary>(&text.into());
        let mut bytes = Vec::new();
        event.write_to(&mut bytes);
        for line in bytes.split(|&b| b == b'\n') {
            prop_assert!(str::from_utf8(line).is_ok());
            prop_assert!(line.strip_suffix(b"\r").unwrap_or(line).len() <= 75);
        }
    }

    /// Any text can be stored, and cannot escape from its property.
    #[test]
    fn text_round_trips(text in any_text(), items in vec(any_text(), 1..5)) {
        let normalize = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");

        let mut event = new_event();
        let mut view = event.view_mut::<Event>().unwrap();
        view.set::<Summary>(&text.as_str().into()).set_param::<TzId>(&text.as_str().into());
        view.set::<Uid>(&Cow::Borrowed(UidStr::new(&text).unwrap()));
        view.push::<Categories>(&items.iter().map(|s| s.as_str().into()).collect());

        let event = reparse(event);
        let view = event.view::<Event>().unwrap();
        let summary = view.get::<Summary>().unwrap().unwrap();
        prop_assert_eq!(&summary.value, &normalize(&text));
        prop_assert_eq!(summary.property.param::<TzId>().unwrap(), normalize(&text));
        let uid = view.get::<Uid>().unwrap().unwrap();
        prop_assert_eq!(uid.value.as_str(), normalize(&text));
        let categories = view.get_all::<Categories>().next().unwrap().unwrap();
        let items: Vec<_> = items.iter().map(|s| normalize(s)).collect();
        prop_assert_eq!(categories.value, items);
    }
}

// ============================================================================
// Corpus
// ============================================================================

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
    lines.retain(|line| !line.is_empty());
    lines.sort();
    lines
}

/// Requires `just fetch-ics-fixtures`.
#[test]
#[ignore]
fn corpus_is_preserved() {
    fn visit(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("fixtures have been fetched") {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, files);
            } else if path.extension().is_some_and(|e| e == "ics") {
                files.push(path);
            }
        }
    }

    let mut files = Vec::new();
    visit(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures").as_ref(),
        &mut files,
    );
    files.sort();

    let (mut rejected, mut skipped, mut read, mut imprecise) = (0, 0, 0, 0);
    let mut errors = Vec::new();
    for path in &files {
        let name = path.file_name().unwrap().display();
        let source = std::fs::read(path).unwrap();
        let document = match Document::parse(&source) {
            Ok(document) => document,
            Err(error) => {
                eprintln!("REJECTED {name}: {error}");
                rejected += 1;
                continue;
            }
        };

        let written = document.to_bytes();
        let mut accounted = logical_lines(&written);
        for line in &document.skipped {
            eprintln!("SKIPPED  {name}:{}: {}", line.source_line, line.reason);
            accounted.push(line.content.to_vec());
            skipped += 1;
        }
        accounted.sort();
        assert_eq!(accounted.len(), logical_lines(&source).len(), "{name}");
        for (a, b) in accounted.iter().zip(logical_lines(&source)) {
            // Whitespace around component names is not kept.
            let is_delimiter = |l: &[u8]| l.starts_with(b"BEGIN:") || l.starts_with(b"END:");
            let b = if is_delimiter(&b) {
                b.trim_ascii_end()
            } else {
                &b[..]
            };
            assert!(a == b, "{name}: {a:?} != {b:?}");
        }

        fn visit_component(component: &Component<'_>, f: &mut dyn FnMut(&Component<'_>)) {
            f(component);
            component
                .components
                .iter()
                .for_each(|c| visit_component(c, f));
        }
        macro_rules! check {
            ($component:ident; $($kind:ident {
                once: $($once:ident),+; $(many: $($many:ident),+;)?
            })+) => {$(
                if let Some(view) = $component.view::<component::$kind>() {
                    $(match view.get::<property::$once>() {
                        Ok(value) => read += usize::from(value.is_some()),
                        Err(error) => errors.push(format!("{name}: {error}")),
                    })+
                    $($(for value in view.get_all::<property::$many>() {
                        match value {
                            Ok(_) => read += 1,
                            Err(error) => errors.push(format!("{name}: {error}")),
                        }
                    })+)?
                }
            )+};
        }
        let mut check_component = |component: &Component<'_>| {
            macro_rules! timestamps {
                ($($kind:ident: $($property:ident),+;)+) => {$($(
                    if let Some(view) = component.view::<component::$kind>()
                        && view.get::<$property>().is_err()
                        && view.get_lenient::<$property>().is_ok()
                    {
                        imprecise += 1;
                    }
                )+)+};
            }
            timestamps! {
                Event: DtStamp, Created, LastModified;
                Todo: DtStamp, Created, LastModified, Completed;
                Journal: DtStamp, Created, LastModified;
                FreeBusy: DtStamp;
                TimeZone: LastModified;
            }
            check! { component;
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
        };
        document
            .components
            .iter()
            .for_each(|c| visit_component(c, &mut check_component));
    }
    errors
        .iter()
        .for_each(|error| eprintln!("ERROR    {error}"));
    eprintln!(
        "{} files, {rejected} rejected, {skipped} lines skipped, {read} properties read, \
         {} errors of which {imprecise} are imprecise timestamps",
        files.len(),
        errors.len(),
    );
}
