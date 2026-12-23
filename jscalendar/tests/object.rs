//! Access to the properties of objects.

use jscalendar::{
    KindError, Object, ObjectMap, ParseError, ReadErrorKind,
    object::{
        AbsoluteTrigger, Alert, Event, Group, Link, Location, OffsetTrigger, Participant, Relation,
        v1::Task,
    },
    property::*,
    value::{self, DateTime, DisplayPurpose, Id, Local, LocationType, Token, Utc},
};
use proptest::{collection::vec, prelude::*};
use serde_json::{Value, json};

fn event(mut value: Value) -> Object<Event> {
    value["@type"] = "Event".into();
    Object::from_value(value).unwrap()
}

fn date_time<M>(text: &str, marker: M) -> DateTime<M> {
    let value = event(json!({ "start": text }));
    let DateTime { date, time, .. } = value.require::<Start>().unwrap();
    DateTime { date, time, marker }
}

fn id(text: &str) -> &Id {
    Id::new(text).unwrap()
}

#[test]
fn objects_must_have_the_right_type() {
    let error = |value| Object::<Event>::from_value(value).unwrap_err();
    let expected = "Event";
    assert_eq!(
        error(json!([])),
        KindError::NotAnObject {
            expected,
            actual: "an array"
        }
    );
    assert_eq!(error(json!({})), KindError::Untyped { expected });
    assert_eq!(error(json!({"@type": 5})), KindError::Untyped { expected });
    let actual = "Task".to_owned();
    assert_eq!(
        error(json!({"@type": "Task"})),
        KindError::Mismatch { expected, actual }
    );

    assert!(matches!(
        Object::<Event>::parse("{"),
        Err(ParseError::Json(_))
    ));
    assert!(matches!(
        Object::<Event>::parse("{}"),
        Err(ParseError::Kind(_))
    ));
    assert_eq!(
        Object::<Task>::new(),
        Object::parse(r#"{"@type": "Task"}"#).unwrap()
    );
}

#[test]
fn objects_can_be_borrowed_from_json() {
    let mut value = json!({"list": [{"@type": "Event", "title": "a"}]});
    let event = Object::<Event>::from_value_mut(&mut value["list"][0]).unwrap();
    event.set::<Title>("b");
    assert_eq!(value["list"][0]["title"], "b");
    let event = Object::<Event>::from_value_ref(&value["list"][0]).unwrap();
    assert_eq!(event.get::<Title>(), Ok(Some("b")));
}

#[test]
fn objects_can_be_part_of_other_types() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Response {
        event: Object<Event>,
    }

    let json = r#"{"event":{"@type":"Event","x":1}}"#;
    let response: Response = serde_json::from_str(json).unwrap();
    assert_eq!(serde_json::to_string(&response).unwrap(), json);
    assert!(serde_json::from_str::<Response>(r#"{"event":{"@type":"Group"}}"#).is_err());
}

#[test]
fn errors_are_confined_to_one_property() {
    let event = event(json!({
        "title": 5,
        "start": "tomorrow",
        "uid": "1",
        "keywords": {"a": true, "b": false},
        "locations": {"a": {}, "b": {"@type": "Link"}},
        "links": {"a b": {}},
    }));
    assert_eq!(event.require::<Uid>().unwrap().as_str(), "1");
    let message = |error: jscalendar::ReadError| error.to_string();
    assert_eq!(
        event.get::<Title>().map_err(message),
        Err("invalid title: expected a string, not a number".to_owned())
    );
    assert_eq!(
        event.get::<Start>().map_err(message),
        Err("invalid start: expected a date and time such as \"2026-01-31T12:00:00\"".to_owned())
    );
    assert_eq!(
        event.get::<Keywords>().map_err(message),
        Err("invalid keywords/b: expected true".to_owned())
    );
    assert_eq!(
        event.get::<Locations>().map_err(message),
        Err("invalid locations/b: expected an object of type Location, not Link".to_owned())
    );
    assert_eq!(
        event.get::<Links>().map_err(message),
        Err("invalid links/a b: expected between 1 and 255 letters, digits, hyphens, or underscores"
            .to_owned())
    );
    assert_eq!(
        event.require::<Updated>().map_err(message),
        Err("updated is missing".to_owned())
    );
}

#[test]
fn null_is_equivalent_to_absence() {
    let mut event = event(json!({"timeZone": null, "locations": null}));
    assert_eq!(event.get::<TimeZone>(), Ok(None));
    assert_eq!(event.get_mut::<Locations>().unwrap(), None);
    assert!(event.get_or_insert::<Locations>().unwrap().is_empty());
}

/// Every property which is set can be read, and has the expected representation.
#[test]
fn representations() {
    fn check<K, P>(value: impl Fn() -> <P::Codec as Codec>::Value<'static>, expected: Value)
    where
        K: jscalendar::object::ObjectKind,
        P: PropertyOf<K>,
        for<'t> <P::Codec as Codec>::Value<'t>: PartialEq + std::fmt::Debug,
    {
        let mut object = Object::<K>::new();
        object.set::<P>(value());
        assert_eq!(object.as_map()[P::NAME], expected);
        let mut other = Object::<K>::new();
        other.set::<P>(object.get::<P>().unwrap().unwrap());
        assert_eq!(other, object);
    }

    check::<Event, Title>(|| "é\n", json!("é\n"));
    check::<Event, Uid>(|| value::Uid::new("1").unwrap(), json!("1"));
    check::<Event, Version>(|| value::Version::V2, json!("2.0"));
    check::<Event, Start>(
        || date_time("2026-01-05T12:00:09", Local),
        json!("2026-01-05T12:00:09"),
    );
    check::<Event, Created>(
        || date_time("2026-01-05T12:00:00", Utc),
        json!("2026-01-05T12:00:00Z"),
    );
    check::<Event, Sequence>(|| 3, json!(3));
    check::<Event, ShowWithoutTime>(|| true, json!(true));
    check::<Event, Priority>(|| value::Priority::C3, json!(9));
    check::<Event, Method>(
        || Token::Known(value::Method::DeclineCounter),
        json!("declinecounter"),
    );
    check::<Event, Privacy>(|| Token::Known(value::Privacy::Secret), json!("secret"));
    check::<Event, Privacy>(
        || Token::Unknown("example.com:x".into()),
        json!("example.com:x"),
    );
    check::<Event, Color>(|| value::Color::Rgb(255, 128, 0), json!("#ff8000"));
    check::<Event, Keywords>(|| vec!["a", "b"], json!({"a": true, "b": true}));
    check::<Event, Locale>(
        || value::LanguageTag::parse("en-GB").unwrap(),
        json!("en-GB"),
    );
    check::<Location, Coordinates>(|| value::GeoUri::new("geo:1,2").unwrap(), json!("geo:1,2"));
    check::<Location, LocationTypes>(
        || vec![Token::Known(LocationType::Hotel)],
        json!({"hotel": true}),
    );
    check::<Link, Rel>(|| Token::Known(value::LinkRelation::Icon), json!("icon"));
    check::<Link, Display>(
        || {
            vec![
                Token::Known(DisplayPurpose::Badge),
                Token::Known(DisplayPurpose::FullSize),
            ]
        },
        json!({"badge": true, "fullsize": true}),
    );
    check::<Participant, ParticipationStatus>(
        || Token::Known(value::ParticipationStatus::NeedsAction),
        json!("needs-action"),
    );
    check::<Participant, Email>(
        || value::EmailAddress::new("a@b.c").unwrap(),
        json!("a@b.c"),
    );
    check::<Participant, v1::SendTo>(
        || vec![("imip", value::Uri::new("mailto:a@b.c").unwrap())],
        json!({"imip": "mailto:a@b.c"}),
    );
    check::<jscalendar::object::v1::TimeZoneRule, v1::OffsetTo>(
        || value::UtcOffset {
            sign: value::Sign::Neg,
            hour: value::Hour::new(3).unwrap(),
            minute: value::Minute::new(30).unwrap(),
            second: calendar_types::time::NonLeapSecond::new(0).unwrap(),
        },
        json!("-03:30"),
    );
}

#[test]
fn values_of_either_version_can_be_read() {
    let get = |value: Value| {
        let link = Object::<Link>::from_value(json!({"@type": "Link", "display": value})).unwrap();
        link.get::<Display>().map(Option::unwrap)
    };
    let badge = Token::Known(DisplayPurpose::Badge);
    assert_eq!(get(json!("badge")), Ok(vec![badge.clone()]));
    assert_eq!(get(json!({"badge": true})), Ok(vec![badge]));

    let color = |text: &str| {
        event(json!({ "color": text }))
            .get::<Color>()
            .map(Option::unwrap)
    };
    assert_eq!(color("#f80"), Ok(value::Color::Rgb(255, 136, 0)));
    assert_eq!(color("#FF8000"), Ok(value::Color::Rgb(255, 128, 0)));
    assert!(matches!(color("Red"), Ok(value::Color::Css(_))));
    assert!(color("#ff80").is_err());
    assert!(color("rainbow").is_err());
}

#[test]
fn numbers_must_be_integers() {
    let sequence = |value: Value| event(json!({ "sequence": value })).get::<Sequence>();
    assert_eq!(sequence(json!(2.0)), Ok(Some(2)));
    assert_eq!(sequence(json!((1_u64 << 53) - 1)), Ok(Some((1 << 53) - 1)));
    for value in [
        json!(1.5),
        json!(-1),
        json!(1_u64 << 53),
        json!(1e300),
        json!("1"),
    ] {
        assert!(sequence(value.clone()).is_err(), "{value}");
    }
}

#[test]
fn strings_with_restrictions() {
    let valid = |ok: bool, text: &str| assert!(ok, "{text}");
    for text in ["a@b", "\"a b\"@c", "jürg@zürich.ch"] {
        valid(value::EmailAddress::new(text).is_ok(), text);
    }
    for text in ["", "a", "@b", "a@", "a b@c", "a@b@c", "Jane <a@b>"] {
        valid(value::EmailAddress::new(text).is_err(), text);
    }
    for text in [
        "text/plain",
        "text/html; charset=utf-8",
        "application/vnd.x+json",
    ] {
        valid(value::MediaType::new(text).is_ok(), text);
    }
    for text in ["", "text", "text/", "/plain", "a b/c"] {
        valid(value::MediaType::new(text).is_err(), text);
    }
    for text in ["geo:1,2", "geo:-1.5,2,3;u=5", "GEO:1,2"] {
        valid(value::GeoUri::new(text).is_ok(), text);
    }
    for text in ["", "geo:", "geo:1", "geo:a,b", "http:1,2", "geo:1,2,3,4"] {
        valid(value::GeoUri::new(text).is_err(), text);
    }
    assert_eq!(
        value::GeoUri::new("geo:47.5,-8,100;u=1")
            .unwrap()
            .coordinates(),
        (47.5, -8.0)
    );
    valid(Id::new(&"a".repeat(255)).is_ok(), "255");
    valid(Id::new(&"a".repeat(256)).is_err(), "256");
}

#[test]
fn maps_of_objects() {
    let mut event = Object::<Event>::new();
    let mut location = Object::<Location>::new();
    location.set::<Name>("Zurich");
    let locations = event.get_or_insert::<Locations>().unwrap();
    assert_eq!(locations.insert(id("a"), location.clone()), None);
    assert_eq!(locations.insert(id("b"), Object::new()), None);
    assert_eq!(
        locations.insert(id("b"), location.clone()),
        Some(Object::new())
    );

    locations.get_mut(id("a")).unwrap().set::<Name>("Bern");
    let names = |locations: &ObjectMap<Location>| -> Vec<String> {
        let names = locations
            .iter()
            .map(|(key, location)| format!("{key}={}", location.get::<Name>().unwrap().unwrap()));
        names.collect()
    };
    assert_eq!(
        names(event.get::<Locations>().unwrap().unwrap()),
        ["a=Bern", "b=Zurich"]
    );

    let locations = event.get_mut::<Locations>().unwrap().unwrap();
    assert_eq!(locations.remove(id("b")), Some(location));
    assert_eq!(locations.remove(id("b")), None);
    assert_eq!(locations.len(), 1);

    // The keys of relations are not restricted.
    let related = event.get_or_insert::<RelatedTo>().unwrap();
    related.insert("a b/c", Object::<Relation>::new());
    assert!(
        event
            .get::<RelatedTo>()
            .unwrap()
            .unwrap()
            .get("a b/c")
            .is_some()
    );
}

#[test]
fn entries_of_groups() {
    let mut group = Object::<Group>::parse(
        r#"{"@type": "Group", "entries": [{"@type": "Event"}, {"@type": "Task"}, {"@type": "X"}]}"#,
    )
    .unwrap();
    let entries = group.require::<Entries>().unwrap();
    assert!(matches!(
        entries[..],
        [Entry::Event(_), Entry::Task(_), Entry::Unknown(_)]
    ));

    let event = Object::new();
    group.set::<Entries>(vec![Entry::Event(&event)]);
    assert_eq!(group.require::<Entries>().unwrap().len(), 1);
    let error = Object::<Group>::parse(r#"{"@type": "Group", "entries": [{}]}"#).unwrap();
    assert_eq!(
        error.require::<Entries>().unwrap_err().to_string(),
        "entries/0/@type is missing"
    );
}

#[test]
fn types_of_triggers() {
    let trigger = |value: Value| {
        Object::<Alert>::from_value(json!({"@type": "Alert", "trigger": value})).unwrap()
    };
    let offset = trigger(json!({"offset": "-PT5M"}));
    let Ok(AnyTrigger::Offset(offset)) = offset.require::<Trigger>() else {
        panic!("this is the default type");
    };
    assert_eq!(offset.require::<Offset>().unwrap().to_string(), "-PT5M");
    let absolute = trigger(json!({"@type": "AbsoluteTrigger"}));
    assert!(matches!(
        absolute.require::<Trigger>(),
        Ok(AnyTrigger::Absolute(_))
    ));
    let unknown = trigger(json!({"@type": "example.com:x"}));
    assert!(matches!(
        unknown.require::<Trigger>(),
        Ok(AnyTrigger::Unknown(_))
    ));

    let mut alert = Object::<Alert>::new();
    let mut when = Object::<AbsoluteTrigger>::new();
    when.set::<When>(date_time("2026-01-05T12:00:00", Utc));
    alert.set::<Trigger>(AnyTrigger::Absolute(&when));
    assert_eq!(alert.as_map()["trigger"]["@type"], "AbsoluteTrigger");
    let _: Object<OffsetTrigger> = Object::new();
}

#[test]
fn updates() {
    let mut event = event(json!({"title": "a", "start": 5, "status": "CONFIRMED"}));
    assert_eq!(event.update::<Title>(|title| *title = "b"), Ok(true));
    assert_eq!(event.get::<Title>(), Ok(Some("b")));
    assert_eq!(event.update::<Description>(|_| unreachable!()), Ok(false));
    let error = event.update::<Start>(|_| unreachable!()).unwrap_err();
    assert!(matches!(error.kind, ReadErrorKind::WrongType { .. }));

    // Without an effect, the original representation is kept.
    assert_eq!(event.update::<Status>(|_| {}), Ok(true));
    assert_eq!(event.as_map()["status"], "CONFIRMED");
    assert!(event.remove::<Status>());
    assert!(!event.remove::<Status>());
}

fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        "[a-z0-9:/~T#@.-]{0,20}".prop_map(Value::from),
        prop::sample::select(vec![
            "2026-01-05T12:00:00",
            "2026-01-05T12:00:00Z",
            "PT5M",
            "daily",
            "Event",
            "Location",
            "2.0",
            "1.0",
            "a@b.c",
            "mailto:a@b.c",
            "Europe/Zurich",
            "RecurrenceRule",
        ])
        .prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 40, 6, |inner| {
        let keys = prop::sample::select(vec![
            "@type",
            "uid",
            "version",
            "title",
            "start",
            "timeZone",
            "duration",
            "locations",
            "a",
            "name",
            "links",
            "href",
            "participants",
            "calendarAddress",
            "alerts",
            "trigger",
            "relatedTo",
            "recurrenceRule",
            "recurrenceRules",
            "frequency",
            "count",
            "byDay",
            "recurrenceOverrides",
            "2026-01-05T12:00:00",
            "excluded",
            "locations/a/name",
            "~",
            "",
            "entries",
            "Title",
            "mainLocationId",
            "timeZones",
            "standard",
            "offset",
            "é:é",
            "/",
        ]);
        prop_oneof![
            vec(inner.clone(), 0..6).prop_map(Value::from),
            vec((keys, inner), 0..6).prop_map(|entries| {
                Value::Object(
                    entries
                        .into_iter()
                        .map(|(k, v)| (k.to_owned(), v))
                        .collect(),
                )
            }),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(2000) })]

    /// Nothing panics, however malformed an object is.
    #[test]
    fn arbitrary_objects_can_be_used(entries in vec(any_json(), 1..4)) {
        for value in entries {
            let Value::Object(mut map) = value else { continue };
            map.insert("@type".to_owned(), "Event".into());
            let event = Object::<Event>::from_value(Value::Object(map.clone())).unwrap();
            event.validate();
            event.time_zones();
            if let Ok(instances) = event.instances(|_| Some(Utc)) {
                instances.take(3).for_each(drop);
            }
            prop_assert_eq!(event.as_map(), &map);

            map.insert("@type".to_owned(), "Group".into());
            Object::<Group>::from_value(Value::Object(map)).unwrap().validate();
        }
    }
}
