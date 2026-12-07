use super::*;

fn values(n: usize) -> impl Iterator<Item = String> {
    (0..n).map(|i| format!("v{i}"))
}

/// `name=v0&name=v1...` with `n` values.
fn repeated(name: &str, n: usize) -> String {
    values(n)
        .map(|v| format!("{name}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[test]
fn names_and_values_map_onto_the_search() {
    let r = Query::parse(
        "q=gothic+dress&avatar=shinano&avatar=kipfel&shop=A%20Shop&tag=hair&exclude_tag=nsfw&booth_tag=3D%2BModel\
         &exclude_booth_tag=x&category=hair--short&primary_category=true&booth_category=3D%20Models&feature=quest\
         &feature=nonsense&feature=ma&gender=female&content_rating=nsfw&free=true&price_min=100&price_max=500\
         &published_within=30d&kind=avatar&avatar_support=all&sort=newest&order=asc&page=3&per_page=50",
    )
    .search();
    assert_eq!(r.q.as_deref(), Some("gothic dress"));
    assert!(matches!(r.view, View::Avatars(Support::All)));
    assert_eq!(r.avatars, ["shinano", "kipfel"]);
    assert_eq!(r.authors, ["A Shop"]);
    assert_eq!(r.tags, ["hair"]);
    assert_eq!(r.extags, ["nsfw"]);
    assert_eq!(r.btags, ["3D+Model"]);
    assert_eq!(r.exbtags, ["x"]);
    assert_eq!(r.sc, ["hair--short"]);
    assert!(r.scp);
    assert_eq!(r.bc, ["3D Models"]);
    assert_eq!(r.features, ["quest", "ma"]);
    assert_eq!(r.gender.as_deref(), Some("female"));
    assert!(r.adult == Adult::Only);
    assert!(r.free);
    assert_eq!((r.pmin, r.pmax), (100, 500));
    assert!(matches!(r.range, Some(Range::Days(30))));
    assert!(matches!(r.sort, Sort::Newest));
    assert!(r.asc);
    assert_eq!((r.page, r.page_size), (3, 50));
}

#[test]
fn a_value_outside_its_schema_reads_as_the_default() {
    let r = Query::parse(
        "kind=avatars&gender=other&content_rating=adult&free=1&primary_category=yes&price_min=-5&price_max=-1\
         &published_within=2d&sort=relevant&order=up&page=0&per_page=500",
    )
    .search();
    assert!(matches!(r.view, View::Items));
    assert_eq!(r.gender, None);
    assert!(r.adult == Adult::Safe);
    assert!(!r.free && !r.scp && !r.asc);
    assert_eq!((r.pmin, r.pmax), (0, 0));
    assert!(r.range.is_none());
    assert!(matches!(r.sort, Sort::Relevant));
    assert_eq!((r.page, r.page_size), (1, 20));
    assert_eq!(Query::parse("per_page=0").paging(), (1, 20));
    assert_eq!(Query::parse("per_page=100").paging(), (1, 100));
    assert_eq!(Query::parse("").paging(), (1, 20));
    for (value, rating) in [
        ("safe", Adult::Safe),
        ("suggestive", Adult::Suggestive),
        ("all", Adult::Include),
    ] {
        assert!(
            Query::parse(&format!("content_rating={value}"))
                .search()
                .adult
                == rating,
            "{value}"
        );
    }
    assert!(matches!(
        Query::parse("kind=avatar").search().view,
        View::Avatars(Support::Supported)
    ));
    assert!(!Query::parse("semantic=false").flag("semantic", true));
    assert!(Query::parse("semantic=no").flag("semantic", true));
}

#[test]
fn published_within_wins_over_the_dates() {
    let custom = |q: &str| match Query::parse(q).search().range {
        Some(Range::Custom { from, to }) => {
            (from.map(|d| d.to_string()), to.map(|d| d.to_string()))
        }
        _ => panic!("{q}"),
    };
    assert_eq!(
        custom("published_after=2026-01-02"),
        (Some("2026-01-02".into()), None)
    );
    assert_eq!(
        custom("published_before=2026-03-04&published_after=bad"),
        (None, Some("2026-03-04".into()))
    );
    assert!(matches!(
        Query::parse("published_within=1y&published_after=2026-01-02")
            .search()
            .range,
        Some(Range::Days(365))
    ));
    assert!(Query::parse("published_after=bad").search().range.is_none());
}

#[test]
fn a_single_valued_name_reads_its_first_value() {
    let q = Query::parse("sort=price&q=one&sort=newest&q=two&page=2&page=9");
    assert_eq!(q.get("q"), Some("one"));
    let r = q.search();
    assert!(matches!(r.sort, Sort::Price));
    assert_eq!(r.page, 2);
}

#[test]
fn values_are_trimmed_and_empty_ones_left_out() {
    let q = Query::parse(&format!("tag=+a+&tag=&tag=%20&q={}", "x".repeat(150)));
    assert_eq!(q.list("tag"), ["a"]);
    assert_eq!(q.get("q").unwrap().chars().count(), 100);
    assert_eq!(Query::parse("q=+").search().q, None);
}

#[test]
fn an_empty_first_value_reads_as_the_default() {
    let q = Query::parse("semantic=&semantic=false&sort=+&sort=price&page=&page=3&tag=&tag=a");
    assert!(q.flag("semantic", true));
    assert!(q.sort().is_none());
    assert_eq!(q.paging(), (1, 20));
    assert_eq!(q.list("tag"), ["a"]);
    assert_eq!(
        Query::parse(&format!("avatar=&{}", repeated("avatar", 51)))
            .list("avatar")
            .len(),
        50
    );
}

#[test]
fn a_list_keeps_its_first_values_up_to_its_cap() {
    for (name, cap) in [
        ("tag", 10),
        ("shop", 10),
        ("feature", 10),
        ("avatar", 50),
        ("id", 100),
        ("without", 9),
    ] {
        assert_eq!(
            Query::parse(&repeated(name, cap)).list(name).len(),
            cap,
            "{name}"
        );
        let over = Query::parse(&repeated(name, cap + 1));
        assert_eq!(over.list(name), values(cap).collect::<Vec<_>>(), "{name}");
    }
    let ids = (1..=101)
        .map(|i| format!("id={i}"))
        .collect::<Vec<_>>()
        .join("&");
    assert_eq!(Query::parse(&ids).ids(), (1..=100).collect::<Vec<i64>>());
    assert_eq!(Query::parse("id=1&id=x&id=3").ids(), [1, 3]);
}

#[test]
fn without_reads_groups_in_order_and_only_filter_names() {
    let q = Query::parse(
        "category=a&without=category&without=price_min,price_max&without=q,page,nonsense&without=feature",
    );
    assert_eq!(
        q.without_groups(),
        [
            vec!["category"],
            vec!["price_min", "price_max"],
            vec![],
            vec!["feature"]
        ]
    );
    assert_eq!(
        Query::parse(&repeated("without", 12))
            .without_groups()
            .len(),
        9
    );
    assert!(Query::parse("q=category").without_groups().is_empty());
    assert_eq!(
        Query::parse("kind=avatar&without=kind").without_groups(),
        [vec!["kind"]]
    );
    assert!(matches!(
        Query::parse("kind=avatar")
            .without(&["kind"])
            .filters()
            .view,
        View::Items
    ));
    let q = Query::parse("q=a&price_min=5&category=x&price_max=9&category=y");
    assert_eq!(
        q.without(&["price_min", "price_max"]),
        Query::parse("q=a&category=x&category=y")
    );
}
