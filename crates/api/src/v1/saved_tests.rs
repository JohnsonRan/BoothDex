//! Saved searches in version 1: the routes, and migration 0035, which rewrites the searches saved in the old query
//! grammar on a database that holds them.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::shape_tests::{Site, site_with};

/// Applies the migrations whose version `keep` accepts, as the API's migrator would.
async fn migrate(pool: &PgPool, keep: impl Fn(i64) -> bool) {
    for m in boothdex_core::MIGRATOR.iter().filter(|m| keep(m.version)) {
        sqlx::raw_sql(m.sql.clone()).execute(pool).await.unwrap();
    }
}

const MIGRATION: i64 = 35;

/// An old query, what migration 0035 makes of it, and the items the old API found for it on `CATALOGUE`, recorded
/// before that API was removed. `None` deletes the query (a personal view); `Some("")` with a legacy query keeps the
/// old text.
const CASES: [(&str, Option<&str>, &[i64]); 19] = [
    (
        "q=gothic%20dress&avatars=shinano+airi&sort=newest",
        Some("q=gothic+dress&avatar=shinano&avatar=airi&sort=newest"),
        &[6, 1],
    ),
    // a "+" inside a value is %2B; a space %20
    (
        "authors=Shop%2BB+Shop%20A&btags=zz-ears",
        Some("shop=Shop%2BB&shop=Shop+A&booth_tag=zz-ears"),
        &[2, 3],
    ),
    // the first occurrence of a name wins, an empty one too
    (
        "avatars=airi&avatars=shinano&sort=&sort=price&dir=asc",
        Some("avatar=airi&order=asc"),
        &[6],
    ),
    (
        "v=avatars&asup=all&gender=female",
        Some("kind=avatar&avatar_support=all&gender=female"),
        &[4],
    ),
    ("v=favourites&q=gothic", None, &[]),
    ("v=for-you", None, &[]),
    // the recent view searched the items; an order the old API did not know was trending
    (
        "v=recent&adult=include&pmin=100&pmax=3000&if=ma+liltoon&sort=bogus",
        Some(
            "content_rating=all&feature=ma&feature=liltoon&price_min=100&price_max=3000&sort=trending",
        ),
        &[3],
    ),
    (
        "range=custom&from=2024-01-01&to=2024-02-01&sc=avatar-accessories--backpacks&scp=1",
        Some(
            "category=avatar-accessories--backpacks&primary_category=true&published_after=2024-01-01&published_before=2024-02-01",
        ),
        &[6],
    ),
    (
        "extags=zz-tail&exbtags=nothing&bc=3D%20Clothing&pageSize=500&page=1",
        Some(
            "exclude_tag=zz-tail&exclude_booth_tag=nothing&booth_category=3D+Clothing&per_page=100",
        ),
        &[1, 2],
    ),
    (
        "free=1&adult=include&pmin=100",
        Some("content_rating=all&free=true&price_min=100"),
        &[5],
    ),
    (
        "range=7d&xl=0&typo=0&sem=0&adult=adult_only&q=%20gothic%20+%20+dress",
        Some(
            "q=gothic+dress&content_rating=nsfw&published_within=7d&semantic=false&expand=false&typo=false",
        ),
        &[5],
    ),
    ("adult=suggestive", Some("content_rating=suggestive"), &[6]),
    // several tags meant any of them and now mean all (owner, 2026-12-04)
    (
        "tags=zz-ears+zz-tail",
        Some("tag=zz-ears&tag=zz-tail"),
        &[2, 3],
    ),
    ("q=%FF", Some(""), &[]),
    // an unset price bound, the default page size and the old name of relevance write nothing
    (
        "q=gothic&sem=0&pmin=0&pmax=600&pageSize=20&sort=relevant",
        Some("q=gothic&price_max=600&semantic=false"),
        &[2, 6],
    ),
    // numbers with leading zeros, as Rust parses them
    (
        "bc=3D%20Clothing&pmin=000000000600&pmax=0000000000900",
        Some("booth_category=3D+Clothing&price_min=600&price_max=900"),
        &[1],
    ),
    (
        "bc=3D%20Clothing&pageSize=0000000000000000000001&page=0000000000000000000002&sort=price",
        Some("booth_category=3D+Clothing&sort=price&page=2&per_page=1"),
        &[2],
    ),
    // the largest usize is a page size, one more is not
    (
        "bc=3D%20Clothing&pageSize=18446744073709551615",
        Some("booth_category=3D+Clothing&per_page=100"),
        &[1, 2],
    ),
    (
        "bc=3D%20Clothing&pageSize=18446744073709551616",
        Some("booth_category=3D+Clothing"),
        &[1, 2],
    ),
];

/// `CASES` and the cases too long to write out: a value cut to 100 characters, a list cut to 10 values, and the
/// pairs after the 48th left out.
fn cases() -> Vec<(String, Option<String>, Vec<i64>)> {
    let z: Vec<String> = (1..10).map(|i| format!("z{i}")).collect();
    let cut = (
        format!(
            "bc=3D%20Clothing&extags={}+{}+zz-ears",
            "y".repeat(101),
            z.join("+")
        ),
        format!(
            "exclude_tag={}&{}&booth_category=3D+Clothing",
            "y".repeat(100),
            z.iter()
                .map(|z| format!("exclude_tag={z}"))
                .collect::<Vec<_>>()
                .join("&")
        ),
        vec![1, 2],
    );
    let pairs: Vec<String> = (0..47).map(|i| format!("x{i}=1")).collect();
    let many = (
        format!("{}&bc=3D%20Clothing&free=1", pairs.join("&")),
        "booth_category=3D+Clothing".to_owned(),
        vec![1, 2],
    );
    CASES
        .iter()
        .map(|(old, new, found)| ((*old).to_owned(), new.map(str::to_owned), found.to_vec()))
        .chain([cut, many].map(|(old, new, found)| (old, Some(new), found)))
        .collect()
}

/// Item 1 is for shinano and in the backpacks, item 2 by "Shop+B", item 3 by "Shop A" with both test tags, item 4 an
/// avatar body, item 5 NSFW, new and free, item 6 Suggestive, for airi and primarily in the backpacks.
const CATALOGUE: &str = "
    insert into smart_tags (id, name, display) values (9001, 'zz-ears', 'Zz ears'), (9002, 'zz-tail', 'Zz tail');
    update items set booth_category = '3D Clothing', price_jpy = 800, title = 'gothic dress coat' where id = 1;
    update items set author_name = 'Shop+B', title = 'gothic dress', booth_tags = '{zz-ears}', price_jpy = 500,
                     booth_category = '3D Clothing', published_at = '2024-01-15', content_rating = 'SFW' where id = 2;
    update items set author_name = 'Shop A', booth_tags = '{zz-ears,zz-tail}', price_jpy = 2000, features = '{ma,liltoon}',
                     published_at = now() - interval '2 days' where id = 3;
    insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, booth_category, supported, gender, price_jpy)
    values (4, 'gothic dress', 'c', 'https://example.test', false, 'ok', now(), '3D Characters', true, 'female', 3000),
           (5, 'gothic dress', 'c', 'https://example.test', true, 'ok', now(), null, false, null, 0),
           (6, 'gothic dress', 'c', 'https://example.test', false, 'ok', now(), null, false, null, 150);
    update items set content_rating = 'NSFW', published_at = now() - interval '1 day' where id = 5;
    update items set content_rating = 'Suggestive', features = '{ma}', published_at = '2024-01-20' where id = 6;
    insert into item_avatars (item_id, avatar_slug) values (6, 'airi');
    insert into item_categories (item_id, category_slug, is_primary)
    values (1, 'avatar-accessories--backpacks', false), (6, 'avatar-accessories--backpacks', true);";

async fn user(pool: &PgPool, name: &str) -> i64 {
    sqlx::query_scalar("insert into users (username, email, display_name, password_hash) values ($1, $1 || '@example.test', $1, 'x') returning id")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn ids(body: &Value) -> Vec<i64> {
    body["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{body}"))
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires PostgreSQL with pgvector"]
async fn migration_rewrites_saved_searches_with_the_old_meaning(pool: PgPool) {
    migrate(&pool, |v| v < MIGRATION).await;
    let ann = user(&pool, "ann").await;
    let cases = cases();
    let old: Vec<String> = cases.iter().map(|(old, ..)| old.clone()).collect();
    // as long as the old limit allowed: 50 avatars of 38 characters, whose rewrite is longer than 2000 characters
    let long_slugs: Vec<String> = (0..50).map(|i| format!("{i:0>38}")).collect();
    let long_old = format!("avatars={}", long_slugs.join("+"));
    assert!(long_old.len() <= 2000);
    let ids: Vec<i64> = sqlx::query_scalar("insert into saved_searches (user_id, name, query) select $1, 'n' || n, q from unnest($2::text[]) with ordinality as o(q, n) order by n returning id")
        .bind(ann)
        .bind([old.clone(), vec![long_old.clone()]].concat())
        .fetch_all(&pool)
        .await
        .unwrap();
    migrate(&pool, |v| v >= MIGRATION).await;

    let rows: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("select id, query, legacy_query from saved_searches order by id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut expected: Vec<(i64, String, Option<String>)> = cases
        .iter()
        .zip(&ids)
        .filter_map(|((old, new, _), id)| {
            new.as_ref()
                .map(|new| (*id, new.clone(), new.is_empty().then(|| old.clone())))
        })
        .collect();
    let long_new = long_slugs
        .iter()
        .map(|s| format!("avatar={s}"))
        .collect::<Vec<_>>()
        .join("&");
    assert!(long_new.len() > 2000);
    expected.push((*ids.last().unwrap(), long_new, None));
    assert_eq!(rows, expected);

    // a second run changes nothing
    migrate(&pool, |v| v == MIGRATION).await;
    let again: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("select id, query, legacy_query from saved_searches order by id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(again, expected);
}

/// Every rewritten query finds what the old API found for its old one, on a catalogue each filter narrows; several
/// tags are the owner's one exception and find the items with all of them, a part of what they found.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_rewritten_query_finds_the_same_items(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site = site_with(&pool, CATALOGUE).await;
        let mut found = Vec::new();
        for (old, new, before) in cases() {
            let Some(new) = new.filter(|n| !n.is_empty()) else {
                continue;
            };
            let after = site.get(&format!("/items?{new}")).await;
            assert_eq!(after.status, StatusCode::OK, "{new}: {}", after.body);
            let after = ids(&after.body);
            if old.starts_with("tags=") {
                assert_eq!(
                    (before.as_slice(), after.as_slice()),
                    ([2, 3].as_slice(), [3].as_slice()),
                    "{old}"
                );
            } else {
                assert_eq!(before, after, "{old} -> {new}");
            }
            found.push(after);
        }
        // each case finds some of the six items, so an equal answer is not an empty one or the whole catalogue
        assert!(
            found.iter().all(|f| !f.is_empty() && f.len() < 6),
            "{found:?}"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn saved_searches_answer_in_the_specs_shapes(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site = site_with(&pool, "select 1").await;
        let form = json!({ "display_name": "Ann", "username": "ann", "email": "ann@example.test", "password": "0123456789" });
        assert_eq!(site.ask(Method::POST, "/auth/register", Some(form)).await.status, StatusCode::CREATED);
        let save = |name: &str, query: &str| site.ask(Method::POST, "/me/saved-searches", Some(json!({ "name": name, "query": query })));

        let saved = save(" dresses ", "?q=dress&avatar=shinano").await;
        assert_eq!(saved.status, StatusCode::CREATED);
        let id = saved.body["id"].as_i64().unwrap();
        let feed = "http://127.0.0.1:3000/api/v1/items/feed?q=dress&avatar=shinano";
        assert_eq!(saved.body, json!({ "id": id, "name": "dresses", "query": "q=dress&avatar=shinano", "feed_url": feed }));
        let refused = |r: &super::shape_tests::Answer| (r.status, r.body["code"].as_str().map(str::to_owned));
        let bad = (StatusCode::BAD_REQUEST, Some("bad_saved_search".to_owned()));
        assert_eq!(refused(&save("n", &"q".repeat(4001)).await), bad);
        assert_eq!(refused(&save("n", "q=a b").await), bad);
        assert_eq!(refused(&save(" ", "q=a").await), bad);
        assert_eq!(save("n", &format!("q={}", "a".repeat(3998))).await.status, StatusCode::CREATED);

        // a search the migration could not read lists its old query, and no feed
        let ann: i64 = sqlx::query_scalar("select id from users where username = 'ann'").fetch_one(&pool).await.unwrap();
        let legacy: i64 = sqlx::query_scalar("insert into saved_searches (user_id, name, query, legacy_query, created_at) values ($1, 'old', '', 'q=%FF', now() - interval '1 day') returning id")
            .bind(ann)
            .fetch_one(&pool)
            .await
            .unwrap();
        let listed = site.get("/me/saved-searches").await;
        let items = listed.body["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[2], json!({ "id": legacy, "name": "old", "query": "", "feed_url": null, "legacy_query": "q=%FF" }));
        assert_eq!(items[1]["id"], id);

        let renamed = site.ask(Method::PATCH, &format!("/me/saved-searches/{id}"), Some(json!({ "name": "gowns" }))).await;
        assert_eq!((renamed.status, &renamed.body["name"], &renamed.body["feed_url"]), (StatusCode::OK, &json!("gowns"), &json!(feed)));
        assert_eq!(refused(&site.ask(Method::PATCH, &format!("/me/saved-searches/{id}"), Some(json!({ "name": "" }))).await), bad);

        // another account's search is unknown to this one, and stays as it was
        let other = user(&pool, "bob").await;
        let theirs: i64 = sqlx::query_scalar("insert into saved_searches (user_id, name, query) values ($1, 'theirs', 'q=b') returning id").bind(other).fetch_one(&pool).await.unwrap();
        let path = format!("/me/saved-searches/{theirs}");
        assert_eq!(refused(&site.ask(Method::PATCH, &path, Some(json!({ "name": "stolen" }))).await), (StatusCode::NOT_FOUND, Some("unknown_saved_search".to_owned())));
        assert_eq!(site.ask(Method::DELETE, &path, None).await.status, StatusCode::NO_CONTENT);
        let kept: (String, i64) = sqlx::query_as("select name, count(*) over () from saved_searches where id = $1").bind(theirs).fetch_one(&pool).await.unwrap();
        assert_eq!(kept.0, "theirs");

        assert_eq!(site.ask(Method::DELETE, &format!("/me/saved-searches/{id}"), None).await.status, StatusCode::NO_CONTENT);
        assert_eq!(site.get("/me/saved-searches").await.body["items"].as_array().unwrap().len(), 2);
    })
    .await;
}

/// The saved-search limit refuses one more; `Site` is the router `main` serves.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn the_hundred_and_first_saved_search_is_refused(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site: Site = site_with(&pool, "select 1").await;
        let form = json!({ "display_name": "Ann", "username": "ann", "email": "ann@example.test", "password": "0123456789" });
        assert_eq!(site.ask(Method::POST, "/auth/register", Some(form)).await.status, StatusCode::CREATED);
        sqlx::query("insert into saved_searches (user_id, name, query) select u.id, 'n', 'q=' || g from users u, generate_series(1, 100) g").execute(&pool).await.unwrap();
        let more = site.ask(Method::POST, "/me/saved-searches", Some(json!({ "name": "n", "query": "q=x" }))).await;
        assert_eq!((more.status, &more.body["code"]), (StatusCode::CONFLICT, &json!("saved_search_limit")));
    })
    .await;
}
