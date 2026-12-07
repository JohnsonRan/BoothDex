//! The job option table and the check of requested options.

use serde_json::{Value, json};

use super::{Bound, JobKind, PARAMS, UNLIMITED, check_params, flag_param, int_param};

fn check(kind: &str, params: Value) -> Result<(), String> {
    check_params(JobKind::parse(kind).unwrap(), &params)
}

#[test]
fn each_option_is_listed_once_with_a_default_inside_its_bounds() {
    for (i, (kind, key, bound)) in PARAMS.iter().enumerate() {
        assert!(
            !PARAMS[..i].iter().any(|(k, n, _)| k == kind && n == key),
            "{key} twice for {kind:?}"
        );
        if let Bound::Int { min, max, default } = *bound {
            assert!(
                min <= max && (default == UNLIMITED || (min..=max).contains(&default)),
                "{kind:?} {key}"
            );
        }
    }
}

#[test]
fn the_owner_bounds_hold() {
    let int = |kind: &str, key: &str| {
        PARAMS
            .iter()
            .find(|(k, n, _)| k.as_str() == kind && *n == key)
            .map(|p| p.2)
            .unwrap()
    };
    for (kind, delay) in [
        ("incremental", 700),
        ("details", 500),
        ("refresh", 700),
        ("sweep", 800),
    ] {
        assert_eq!(
            int(kind, "delay_ms"),
            Bound::Int {
                min: 300,
                max: 10_000,
                default: delay
            },
            "{kind}"
        );
    }
    for (kind, key, min, max, default) in [
        ("refresh", "batch", 1, 5_000, 1_500),
        ("enrich", "batch", 1, 5_000, 200),
        ("embed", "batch", 1, 256, 64),
        ("incremental", "max_pages", 1, 10_000, 40),
        ("sweep", "max_pages", 1, 10_000, 10_000),
        ("incremental", "start_page", 1, 10_000, 1),
        ("details", "limit", 0, 1_000_000, UNLIMITED),
        ("embed", "limit", 0, 1_000_000, UNLIMITED),
        ("sweep", "max_confirm", 0, 10_000, 3_000),
        ("localize", "max_tags", 0, 2_000, 400),
        ("enrich", "concurrency", 1, 16, 4),
        ("embed", "concurrency", 1, 16, 8),
    ] {
        assert_eq!(
            int(kind, key),
            Bound::Int { min, max, default },
            "{kind} {key}"
        );
    }
    for (kind, key) in [
        ("incremental", "full"),
        ("enrich", "relink_only"),
        ("localize", "force"),
    ] {
        assert_eq!(int(kind, key), Bound::Flag);
    }
}

#[test]
fn listed_options_within_bounds_pass() {
    assert_eq!(check("refresh", Value::Null), Ok(()));
    assert_eq!(check("refresh", json!({})), Ok(()));
    assert_eq!(
        check(
            "incremental",
            json!({ "max_pages": 5000, "full": true, "start_page": 1200, "delay_ms": 300 })
        ),
        Ok(())
    );
    assert_eq!(
        check(
            "sweep",
            json!({ "max_pages": 10_000, "max_confirm": 0, "delay_ms": 10_000 })
        ),
        Ok(())
    );
    assert_eq!(check("details", json!({ "limit": 0 })), Ok(()));
    assert_eq!(
        check(
            "embed",
            json!({ "limit": 1_000_000, "batch": 256, "concurrency": 16 })
        ),
        Ok(())
    );
    assert_eq!(
        check(
            "enrich",
            json!({ "relink_only": false, "batch": 5_000, "concurrency": 1 })
        ),
        Ok(())
    );
    assert_eq!(
        check("localize", json!({ "force": true, "max_tags": 0 })),
        Ok(())
    );
    // details' schedule as migration 0018 set it
    assert_eq!(check("details", json!({ "limit": 1000 })), Ok(()));
}

#[test]
fn values_outside_the_bounds_or_of_another_type_are_refused() {
    let delay = Err("delay_ms must be a whole number from 300 to 10000".to_owned());
    for v in [
        json!(0),
        json!(299),
        json!(10_001),
        json!(-1),
        json!(40.0),
        json!("700"),
        json!(true),
        Value::Null,
        json!([700]),
        json!({ "ms": 700 }),
    ] {
        assert_eq!(check("refresh", json!({ "delay_ms": v })), delay, "{v}");
    }
    let huge: Value = serde_json::from_str("9223372036854775808").unwrap();
    assert_eq!(
        check("refresh", json!({ "batch": huge })),
        Err("batch must be a whole number from 1 to 5000".into())
    );
    assert_eq!(
        check("refresh", json!({ "batch": 5_001 })),
        Err("batch must be a whole number from 1 to 5000".into())
    );
    assert_eq!(
        check("embed", json!({ "batch": 257 })),
        Err("batch must be a whole number from 1 to 256".into())
    );
    assert_eq!(
        check("localize", json!({ "max_tags": -1 })),
        Err("max_tags must be a whole number from 0 to 2000".into())
    );
    assert_eq!(
        check("localize", json!({ "force": 1 })),
        Err("force must be true or false".into())
    );
    for (kind, key) in [
        ("refresh", "batch"),
        ("incremental", "max_pages"),
        ("incremental", "start_page"),
        ("embed", "concurrency"),
        ("details", "delay_ms"),
    ] {
        assert!(check(kind, json!({ key: 0 })).is_err(), "{kind} {key} 0");
    }
    for top in [json!([]), json!("x"), json!(1), json!(true)] {
        assert_eq!(
            check("refresh", top),
            Err("options must be an object".into())
        );
    }
}

#[test]
fn an_unlisted_option_is_refused_without_repeating_its_name() {
    for (kind, key) in [
        ("embed", "note"),
        ("incremental", "tag"),
        ("sweep", "tag"),
        ("refresh", "limit"),
        ("embed", "a\0"),
        ("details", "<b>x</b>"),
    ] {
        let refused = check(kind, json!({ key: 1 })).unwrap_err();
        assert_eq!(refused, format!("unknown option for {kind}"));
    }
}

#[test]
fn a_stored_option_runs_within_its_bounds() {
    let int = |kind: &str, params: Value, key: &str| {
        int_param(JobKind::parse(kind).unwrap(), &params, key)
    };
    assert_eq!(int("refresh", json!({}), "batch"), 1_500);
    assert_eq!(int("refresh", json!({ "batch": 99 }), "batch"), 99);
    assert_eq!(int("refresh", json!({ "batch": 0 }), "batch"), 1);
    assert_eq!(int("refresh", json!({ "batch": 99_999 }), "batch"), 5_000);
    assert_eq!(int("refresh", json!({ "delay_ms": -5 }), "delay_ms"), 300);
    assert_eq!(
        int(
            "refresh",
            serde_json::from_str(r#"{"batch": 18446744073709551615}"#).unwrap(),
            "batch"
        ),
        5_000
    );
    for unreadable in [
        json!("40"),
        json!(40.0),
        Value::Null,
        json!([1]),
        json!(true),
    ] {
        assert_eq!(
            int("embed", json!({ "batch": unreadable }), "batch"),
            64,
            "{unreadable}"
        );
    }
    assert_eq!(int("localize", json!({ "max_tags": -1 }), "max_tags"), 0);
    // sweep walks at most 10,000 pages, whatever is stored
    for stored in [
        json!({}),
        json!({ "max_pages": "x" }),
        json!({ "max_pages": 4_294_967_295u64 }),
    ] {
        assert_eq!(
            int("sweep", stored.clone(), "max_pages"),
            10_000,
            "{stored}"
        );
    }
    // an omitted limit stays unlimited; a stored one is bounded
    assert_eq!(int("details", json!({}), "limit"), UNLIMITED);
    assert_eq!(
        int("embed", json!({ "limit": 5_000_000 }), "limit"),
        1_000_000
    );
    assert_eq!(int("details", json!({ "limit": 0 }), "limit"), 0);

    let flag = |kind: &str, params: Value, key: &str| {
        flag_param(JobKind::parse(kind).unwrap(), &params, key)
    };
    assert!(flag("incremental", json!({ "full": true }), "full"));
    assert!(!flag("incremental", json!({ "full": "true" }), "full"));
    assert!(!flag("localize", json!({}), "force"));
}

#[test]
#[should_panic(expected = "tag is not a number option of incremental")]
fn a_job_reading_an_unlisted_option_is_a_mistake() {
    int_param(JobKind::Incremental, &json!({}), "tag");
}
