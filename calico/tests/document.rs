//! Tests for the guarantees of the public API.

use std::borrow::Cow;

use calico::{
    Component, Document, LineError, Property, ReadErrorKind, ReservedNameError, SkipReason,
    StructureErrorKind,
    component::{Alarm, Calendar, ComponentKind, Event, Todo},
    date,
    param::{
        self, CommonName, CuType, DelegatedTo, Display, Language, PartStat, Range, Rsvp, TzId,
    },
    property::*,
    time,
    value::{
        self, Attachment, CalendarUserType, DateTime, DateTimeOrDate, DisplayType,
        Duration as DurationValue, ExDateSeq, ExactDuration, Name as NameToken,
        ParticipationStatus, RDateSeq, Sign, SignedDuration, ThisAndFuture, TimeFormat, Token,
        TriggerValue, Uid as UidStr, Uri, Utc,
    },
};
use proptest::{collection::vec, prelude::*, sample::select};

fn event_source(lines: &str) -> Vec<u8> {
    format!("BEGIN:VEVENT\r\n{lines}END:VEVENT\r\n").into_bytes()
}

fn new_event() -> Component<'static> {
    Component::of::<Event>()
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
        ReadErrorKind::Impossible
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
        attendee.property.param::<PartStat>().unwrap(),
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
    assert_eq!(dtstamp.property.param::<TzId>().unwrap(), None);

    assert!(event.get::<Created>().is_err());
    let created = event.get_lenient::<Created>().unwrap().unwrap();
    assert_eq!(created.value.marker, TimeFormat::Local);
    assert_eq!(
        created.property.param::<TzId>().unwrap().unwrap(),
        "Europe/Zurich"
    );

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
    assert_eq!(
        attendee.property.param::<CommonName>().unwrap().unwrap(),
        "a;b:c,d"
    );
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
        let mut component = Component::of::<C>();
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
    let uri = || Cow::Borrowed(Uri::new("a:b"));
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
        value::StructuredData::Text("a,b".into()),
        "STRUCTURED-DATA;VALUE=TEXT:a\\,b",
    );
    check::<Probe, PData>(
        value::StructuredData::Uri(uri()),
        "STRUCTURED-DATA;VALUE=URI:a:b",
    );
    check::<Probe, PStyled>(
        value::StyledDescription::Other {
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
    check::<Calendar, Version>(value::Version::V2_0, "VERSION:2.0");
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
            vec(select(b"AB:;,=\"\\^ \t\r\n\xC3\xA9\x00".to_vec()), 0..200),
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

    /// Setting a parameter affects nothing else, however malformed the property is.
    #[test]
    fn parameters_can_be_set_on_any_property(
        line in vec(select(b"AB:;,=\"\"^ \r\xC3\x00".to_vec()), 0..30),
        value in any_text(),
    ) {
        let source = [&b"BEGIN:VEVENT\nN;"[..], &line, b":\nEND:VEVENT\n"].concat();
        let mut event = Document::parse(&source).unwrap().components.remove(0);
        let raw_value = event.properties[0].raw_value().into_owned();
        let params = event.properties[0].params().count();

        event.properties[0].set_param::<TzId>(&value.as_str().into());

        let event = reparse(event);
        let property = &event.properties[0];
        prop_assert_eq!(&*property.raw_value(), &raw_value[..]);
        prop_assert_eq!(property.params().count(), params + 1);
        let expected = value.replace("\r\n", "\n").replace('\r', "\n");
        prop_assert_eq!(property.param::<TzId>().unwrap().unwrap(), expected);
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
        view.set::<Uid>(&Cow::Borrowed(UidStr::new(&text)));
        view.push::<Categories>(&items.iter().map(|s| s.as_str().into()).collect());

        let event = reparse(event);
        let view = event.view::<Event>().unwrap();
        let summary = view.get::<Summary>().unwrap().unwrap();
        prop_assert_eq!(&summary.value, &normalize(&text));
        prop_assert_eq!(summary.property.param::<TzId>().unwrap().unwrap(), normalize(&text));
        let uid = view.get::<Uid>().unwrap().unwrap();
        prop_assert_eq!(uid.value.as_str(), normalize(&text));
        let categories = view.get_all::<Categories>().next().unwrap().unwrap();
        let items: Vec<_> = items.iter().map(|s| normalize(s)).collect();
        prop_assert_eq!(categories.value, items);
    }
}

// ============================================================================
// Parameters
// ============================================================================

#[test]
fn parameters_are_typed() {
    let source = event_source(
        "ATTENDEE;CUTYPE=room;RSVP=maybe;LANGUAGE=de-CH;CN=Doe, Jane;\
         DELEGATED-TO=\"mailto:a@b.c\",\"mailto:d@e.f\":mailto:x@y.z\r\n\
         RECURRENCE-ID;RANGE=ThisAndFuture:20200101T000000Z\r\n",
    );
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();
    let attendee = event
        .get_all::<Attendee>()
        .next()
        .unwrap()
        .unwrap()
        .property;

    let cu_type = attendee.param::<CuType>().unwrap();
    assert_eq!(cu_type, Some(Token::Known(CalendarUserType::Room)));
    assert_eq!(
        attendee.param::<Language>().unwrap().unwrap().as_str(),
        "de-CH"
    );
    // Not a list, so the comma can only be part of the name.
    assert_eq!(
        attendee.param::<CommonName>().unwrap().unwrap(),
        "Doe, Jane"
    );
    let delegates = attendee.param::<DelegatedTo>().unwrap().unwrap();
    let delegates: Vec<_> = delegates.iter().map(|uri| uri.as_str()).collect();
    assert_eq!(delegates, ["mailto:a@b.c", "mailto:d@e.f"]);

    assert_eq!(attendee.param::<PartStat>().unwrap(), None);
    let error = attendee.param::<Rsvp>().unwrap_err();
    assert_eq!(
        error.to_string(),
        "line 2: invalid RSVP: unexpected input at byte 0 of the value"
    );

    let recurrence_id = event.get::<RecurrenceId>().unwrap().unwrap().property;
    assert_eq!(recurrence_id.param::<Range>().unwrap(), Some(ThisAndFuture));
}

#[test]
fn setting_a_parameter_preserves_the_others() {
    let source = event_source("CONFERENCE;X-A=\"b;c\";label=old;X-D=^n:https://x.y\r\n");
    let mut event = Document::parse(&source).unwrap().components.remove(0);
    let conference = &mut event.properties[0];

    conference.set_param::<param::Label>(&"a, \"b\"".into());
    conference.set_param::<Display>(&vec![
        Token::Known(DisplayType::Badge),
        Token::Unknown(NameToken::new("X-Y").unwrap().into()),
    ]);
    assert_eq!(
        format!("{conference:?}"),
        r#"Property("CONFERENCE;X-A=\"b;c\";X-D=^n;LABEL=\"a, ^'b^'\";DISPLAY=BADGE,X-Y:https://x.y")"#
    );
    assert_eq!(
        conference.param::<param::Label>().unwrap().unwrap(),
        "a, \"b\""
    );

    conference.remove_param::<param::Label>();
    assert_eq!(conference.param::<param::Label>().unwrap(), None);
    assert_eq!(conference.params().count(), 3);
}

// ============================================================================
// Request statuses
// ============================================================================

#[test]
fn request_statuses_are_read_leniently() {
    let source = event_source(
        "REQUEST-STATUS:2.0;Success\r\nREQUEST-STATUS:3.7.1;Invalid, sorry;ATTENDEE:a;b\r\n\
         REQUEST-STATUS:9.0;?\r\n",
    );
    let document = Document::parse(&source).unwrap();
    let event = document.components[0].view::<Event>().unwrap();
    let mut statuses = event.get_all::<RequestStatus>();

    let success = statuses.next().unwrap().unwrap().value;
    assert_eq!(
        (&*success.description, success.exception_data),
        ("Success", None)
    );
    let invalid = statuses.next().unwrap().unwrap().value;
    assert_eq!(invalid.code.to_string(), "3.7.1");
    assert_eq!(&*invalid.description, "Invalid, sorry");
    assert_eq!(invalid.exception_data.as_deref(), Some("ATTENDEE:a;b"));
    let unknown = statuses.next().unwrap().unwrap_err();
    assert_eq!(unknown.kind, ReadErrorKind::Impossible);
}

// ============================================================================
// Names known only at runtime
// ============================================================================

#[test]
fn unknown_properties_can_be_read_as_any_type() {
    let source = event_source("X-NOTE:a\\,b\\nc\r\nX-COUNT;VALUE=INTEGER:4\r\n");
    let document = Document::parse(&source).unwrap();
    let [note, count] = &document.components[0].properties[..] else {
        panic!("expected two properties");
    };
    assert_eq!(note.read_as::<Text>().unwrap(), "a,b\nc");
    assert_eq!(count.read_as::<Wire<value::Integer>>().unwrap(), 4);
    assert_eq!(
        note.read_as::<Wire<value::Integer>>()
            .unwrap_err()
            .to_string(),
        "line 2: invalid X-NOTE: unexpected input at byte 0 of the value"
    );
}

#[test]
fn delimiters_are_not_properties() {
    for name in ["BEGIN", "end"] {
        let name = NameToken::new(name).unwrap();
        let result = Property::new::<Text>(name, &"VEVENT".into());
        assert_eq!(result, Err(ReservedNameError));
    }
}

proptest! {
    /// Properties and parameters can be created from any names and any text.
    #[test]
    fn dynamic_properties_round_trip(
        name in "[A-Za-z0-9-]{1,90}",
        param in "[A-Za-z0-9-]{1,90}",
        value in any_text(),
        values in vec(any_text(), 1..4),
    ) {
        prop_assume!(!["BEGIN", "END"].iter().any(|s| s.eq_ignore_ascii_case(&name)));
        let normalize = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");

        let (name, param) = (NameToken::new(&name).unwrap(), NameToken::new(&param).unwrap());
        let mut property = Property::new::<Text>(name, &value.as_str().into()).unwrap();
        property.set_param_values(param, values.iter().map(|v| v.as_str().into()));
        let mut event = new_event();
        event.properties.push(property);

        let event = reparse(event);
        let property = &event.properties[0];
        prop_assert_eq!(property.name(), name.as_str());
        prop_assert_eq!(property.read_as::<Text>().unwrap(), normalize(&value));
        let read = property.params().next().unwrap();
        prop_assert_eq!(read.name(), param.as_str());
        let read: Vec<_> = read.values().map(Result::unwrap).collect();
        prop_assert_eq!(read, values.iter().map(|v| normalize(v)).collect::<Vec<_>>());
    }
}

// ============================================================================
// Updates
// ============================================================================

/// Updates the only property of an event, returning the resulting line.
fn update<P: OnceIn<Event>>(
    line: &str,
    update: impl FnOnce(&mut <P::Codec as Codec>::Value<'_>),
) -> String {
    let source = event_source(&format!("{line}\r\n"));
    let mut document = Document::parse(&source).unwrap();
    let mut event = document.components[0].view_mut::<Event>().unwrap();
    event
        .update::<P>(update)
        .unwrap()
        .expect("the property is present");
    let written = String::from_utf8(document.to_bytes())
        .unwrap()
        .replace("\r\n ", "");
    written.lines().nth(1).unwrap().to_owned()
}

#[test]
fn updates_keep_parameters_which_still_apply() {
    let utc = DateTime {
        date: date!(2026; 1; 5),
        time: time!(12;0;0),
        marker: TimeFormat::Utc,
    };
    let local = DateTime {
        marker: TimeFormat::Local,
        ..utc
    };
    let start = "DTSTART;X-A=1;TZID=Zurich;X-B=\"a;b\":20260101T090000";

    let set = |line: &str, value: DateTimeOrDate| update::<DtStart>(line, |start| *start = value);
    assert_eq!(
        set(start, DateTimeOrDate::DateTime(local)),
        "DTSTART;X-A=1;TZID=Zurich;X-B=\"a;b\":20260105T120000"
    );
    // Neither dates nor times in UTC are relative to a time zone.
    assert_eq!(
        set(start, DateTimeOrDate::DateTime(utc)),
        "DTSTART;X-A=1;X-B=\"a;b\":20260105T120000Z"
    );
    let date = "DTSTART;X-A=1;X-B=\"a;b\";VALUE=DATE:20260105";
    assert_eq!(set(start, DateTimeOrDate::Date(date!(2026; 1; 5))), date);
    assert_eq!(
        set(date, DateTimeOrDate::DateTime(local)),
        "DTSTART;X-A=1;X-B=\"a;b\":20260105T120000"
    );
}

#[test]
fn updates_correct_the_declared_type() {
    let time = |value: &mut DateTimeOrDate| {
        if let DateTimeOrDate::DateTime(time) = value {
            *time = time.add_seconds(1);
        }
    };
    // This is redundant, but true.
    assert_eq!(
        update::<DtStart>("DTSTART;VALUE=date-time:20260101T090000", time),
        "DTSTART;VALUE=date-time:20260101T090001"
    );
    // It is replaced once it no longer is.
    let date = |start: &mut DateTimeOrDate| *start = DateTimeOrDate::Date(date!(2026; 1; 5));
    assert_eq!(
        update::<DtStart>("DTSTART;VALUE=DATE-TIME:20260101T090000", date),
        "DTSTART;VALUE=DATE:20260105"
    );
    assert_eq!(
        update::<DtStart>("DTSTART;VALUE=DATE:20260101T090000", time),
        "DTSTART:20260101T090001"
    );
}

#[test]
fn updates_of_text() {
    let line = "SUMMARY;LANGUAGE=en;ALTREP=\"cid:x\":Lunch";
    let updated = update::<Summary>(line, |summary| summary.to_mut().push_str(", late"));
    assert_eq!(
        updated,
        "SUMMARY;LANGUAGE=en;ALTREP=\"cid:x\":Lunch\\, late"
    );
}

#[test]
fn updates_of_triggers() {
    let source = b"BEGIN:VALARM\r\nTRIGGER;RELATED=END;X-A=1:-PT5M\r\nEND:VALARM\r\n";
    let mut document = Document::parse(source).unwrap();
    let mut alarm = document.components[0].view_mut::<Alarm>().unwrap();
    let time = DateTime {
        date: date!(2026; 1; 5),
        time: time!(12;0;0),
        marker: Utc,
    };
    let trigger = alarm.update::<Trigger>(|trigger| *trigger = TriggerValue::DateTime(time));
    let trigger = trigger.unwrap().unwrap();
    assert_eq!(
        format!("{trigger:?}"),
        r#"Property("TRIGGER;X-A=1;VALUE=DATE-TIME:20260105T120000Z")"#
    );
}

#[test]
fn updates_require_a_readable_property() {
    let source = event_source("DTSTART:soon\r\n");
    let mut document = Document::parse(&source).unwrap();
    let mut event = document.components[0].view_mut::<Event>().unwrap();
    assert_eq!(event.update::<Summary>(|_| unreachable!()), Ok(None));
    let error = event.update::<DtStart>(|_| unreachable!()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "line 2: invalid DTSTART: unexpected input at byte 0 of the value"
    );
    assert_eq!(document.to_bytes(), source);
}

#[test]
fn updates_apply_to_the_property_which_is_read() {
    let source = event_source("SUMMARY:a\r\nUID:1\r\nSUMMARY:b\r\n");
    let mut document = Document::parse(&source).unwrap();
    let mut event = document.components[0].view_mut::<Event>().unwrap();
    event
        .update::<Summary>(|summary| *summary = "c".into())
        .unwrap();
    assert_eq!(
        document.to_bytes(),
        event_source("SUMMARY:c\r\nUID:1\r\nSUMMARY:b\r\n")
    );
}

#[test]
fn calendars_are_found_among_other_components() {
    let source = b"BEGIN:VEVENT\nEND:VEVENT\nBEGIN:vcalendar\nEND:vcalendar\nBEGIN:VCALENDAR\nEND:VCALENDAR\n";
    let document = Document::parse(source).unwrap();
    let names: Vec<_> = document
        .calendars()
        .map(|calendar| calendar.component().name())
        .collect();
    assert_eq!(names, ["vcalendar", "VCALENDAR"]);
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

    /// An update without an effect changes nothing, however unusually the property is written.
    #[test]
    fn updates_without_an_effect_change_nothing(
        params in "(;[A-Z]{1,3}=[a-z\":,^ ]{0,5}|;VALUE=(DATE|TEXT|DATE-TIME)|;TZID=x|;ENCODING=8BIT){0,4}",
        time in "(2026010[1-9](T09000[0-9]Z?)?)",
        text in "[ab\\\\;,n é]{0,20}",
    ) {
        let source = event_source(&format!("DTSTART{params}:{time}\r\nsummary{params}:{text}\r\n"));
        let mut document = Document::parse(&source).unwrap();
        let before = document.clone();
        let mut event = document.components[0].view_mut::<Event>().unwrap();
        // An unbalanced quote may extend over the value, in which case it cannot be read.
        let _ = event.update::<DtStart>(|_| {});
        let _ = event.update::<Summary>(|_| {});
        prop_assert_eq!(document, before);
    }

    /// The new value is read back, and unrelated parameters are kept.
    #[test]
    fn updates_take_effect(
        param in any_text(),
        old in any_text(),
        new in any_text(),
    ) {
        let mut event = new_event();
        let mut view = event.view_mut::<Event>().unwrap();
        view.set::<Summary>(&old.into()).set_param::<CommonName>(&param.as_str().into());
        let before = view.as_view().component().properties[0].param::<CommonName>().unwrap().unwrap().into_owned();
        view.update::<Summary>(|summary| *summary = new.clone().into()).unwrap();

        let event = reparse(event);
        let summary = event.view::<Event>().unwrap().get::<Summary>().unwrap().unwrap();
        prop_assert_eq!(summary.value, new.replace("\r\n", "\n").replace('\r', "\n"));
        prop_assert_eq!(summary.property.param::<CommonName>().unwrap().unwrap(), before);
    }
}

// ============================================================================
// Shared sources
// ============================================================================

#[cfg(feature = "bytes")]
mod shared {
    use bytes::Bytes;

    use super::*;

    #[test]
    fn values_point_into_the_source() {
        let source = Bytes::from(event_source("SUMMARY:plain\r\nLOCATION:x\r\n"));
        let range = source.as_ptr_range();
        let document = Document::parse_bytes(source).unwrap();
        // Neither cloning nor detaching a component copies its properties.
        let event = document.components[0].clone().into_owned();
        drop(document);

        let summary = event
            .view::<Event>()
            .unwrap()
            .get::<Summary>()
            .unwrap()
            .unwrap();
        let Cow::Borrowed(value) = summary.value else {
            panic!("the value should not have been copied");
        };
        assert_eq!(value, "plain");
        assert!(range.contains(&value.as_ptr()));
    }

    #[test]
    fn documents_outlive_their_scope() {
        let document = {
            let source = Bytes::from(event_source("SUMMARY:a\\nb\r\n"));
            Document::parse_bytes(source).unwrap()
        };
        let summary = std::thread::spawn(move || {
            let event = document.components[0].view::<Event>().unwrap();
            event.get::<Summary>().unwrap().unwrap().value.into_owned()
        });
        assert_eq!(summary.join().unwrap(), "a\nb");
    }

    #[test]
    fn modification_does_not_affect_clones() {
        let source = Bytes::from(event_source("SUMMARY:old\r\n"));
        let original = Document::parse_bytes(source.clone()).unwrap();
        let mut modified = original.clone();
        let mut event = modified.components[0].view_mut::<Event>().unwrap();
        event.set::<Summary>(&"new".into());

        assert_eq!(original.to_bytes(), source);
        assert_eq!(modified.to_bytes(), event_source("SUMMARY:new\r\n"));
    }

    proptest! {
        /// How a source is stored makes no difference to how it is parsed.
        #[test]
        fn storage_is_unobservable(
            lines in vec(
                select(vec![
                    &b"BEGIN:VEVENT\r\nSUMMARY:a\r\n b\r\nEND:VEVENT"[..],
                    b"BEGIN:X-Odd\nN;P=1:2\nnot a\n\tproperty\nEND:x-odd",
                    b"BEG\r\n IN: vevent \nBEGIN:VALARM\nEND:VALARM\nEND:VEVENT",
                    b"SUMMARY:outside",
                    b"\xFF",
                    b"BEGIN:VEVENT",
                    b"END:VEVENT",
                ]),
                0..6,
            ),
        ) {
            let source = lines.join(&b"\r\n"[..]);
            let borrowed = Document::parse(&source);
            let shared = Document::parse_bytes(Bytes::copy_from_slice(&source));
            prop_assert_eq!(shared, borrowed);
        }
    }
}
