//! The owner's rulings of 2026-12-04 on version 1's filters and orders, through the served router: several tags keep
//! items with every one of them, favourites come newest first, and `kind=avatar` narrows the personal views.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::items::{Over, request};
use super::query::Query;
use super::shape_tests::{Answer, site_with};
use crate::search_request::{Sort, Support, View};

fn ids(page: &Answer) -> Vec<i64> {
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    page.body["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect()
}

/// Item 1 has both test tags, item 2 one of them: "any" finds both, "every" item 1 only.
const TAGS: &str = "insert into smart_tags (id, name, display) values (9001, 'zz-ears', 'Zz ears'), (9002, 'zz-tail', 'Zz tail');
                    update items set booth_tags = '{zz-ears,zz-tail}' where id = 1;
                    update items set booth_tags = '{zz-ears}' where id = 2;";

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn several_tags_keep_items_with_every_one(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site = site_with(&pool, TAGS).await;
        assert_eq!(ids(&site.get("/items?tag=zz-ears&tag=zz-tail").await), [1]);
        assert_eq!(ids(&site.get("/items?booth_tag=zz-ears&booth_tag=zz-tail").await), [1]);
        assert_eq!(ids(&site.get("/items?tag=zz-ears").await), [1, 2]);
        // an exclusion leaves out items with any of its tags
        assert_eq!(ids(&site.get("/items?exclude_booth_tag=zz-tail&exclude_booth_tag=nothing").await), [2, 3]);
        // the old API keeps "any" until it is removed
        let old = site.http.get(format!("{}/search?btags=zz-ears+zz-tail", site.base.trim_end_matches("/v1"))).send().await.unwrap();
        let old: Value = old.json().await.unwrap();
        assert_eq!(old["count"], 2, "{old}");
    })
    .await;
}

/// Item 4 is an avatar body for women, supported; item 1 is clothing.
const BODIES: &str = "insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, booth_category, supported, gender)
                      values (4, 't', 'c', 'https://example.test', false, 'ok', now(), '3D Characters', true, 'female');
                      update items set booth_category = '3D Clothing' where id = 1;";

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn favourites_come_newest_first_and_narrow_to_avatar_bodies(pool: PgPool) {
    crate::search_tests::multi_thread(async move {
        let site = site_with(&pool, BODIES).await;
        let form = json!({ "display_name": "Ann", "username": "ann", "email": "ann@example.test", "password": "0123456789" });
        assert_eq!(site.ask(Method::POST, "/auth/register", Some(form)).await.status, StatusCode::CREATED);
        // favourited 2, then 4, then 1; the catalogue's own order is 1, 2, 4
        for id in [2, 4, 1] {
            assert_eq!(site.ask(Method::PUT, &format!("/me/favorites/{id}"), None).await.status, StatusCode::NO_CONTENT);
        }
        let newest = site.get("/me/favorites").await;
        assert_eq!((ids(&newest), &newest.body["sort"]), (vec![1, 4, 2], &json!("favorited")));
        assert_eq!(ids(&site.get("/me/favorites?sort=bogus").await), [1, 4, 2]);
        assert_eq!(ids(&site.get("/me/favorites?order=asc").await), [2, 4, 1]);
        assert_eq!(ids(&site.get("/me/favorites?per_page=1&page=2").await), [4]);
        assert_eq!(site.get("/me/favorites?sort=trending").await.body["sort"], "trending");
        // a named order wins, `relevance` too: without text it orders by trending (the catalogue's 1, 2, 4)
        let relevance = site.get("/me/favorites?sort=relevance").await;
        assert_eq!((ids(&relevance), &relevance.body["sort"]), (vec![1, 2, 4], &json!("trending")));

        // kind=avatar narrows the favourites as it narrows /items, with its support and gender
        assert_eq!(ids(&site.get("/me/favorites?kind=avatar").await), [4]);
        assert_eq!(ids(&site.get("/me/favorites?kind=avatar&avatar_support=unsupported").await), Vec::<i64>::new());
        assert_eq!(ids(&site.get("/me/favorites?kind=avatar&gender=male").await), Vec::<i64>::new());
        assert_eq!(ids(&site.get("/me/favorites?gender=male").await), [1, 4, 2]);
        let facets = |path: &'static str| {
            let site = &site;
            async move { site.get(path).await.body["booth_categories"].clone() }
        };
        assert_eq!(facets("/me/favorites/facets").await, json!({ "3D Characters": 1, "3D Clothing": 1 }));
        assert_eq!(facets("/me/favorites/facets?kind=avatar").await, json!({ "3D Characters": 1 }));
        assert_eq!(ids(&site.get("/items?kind=avatar").await), [4]);
    })
    .await;
}

/// Both personal views keep `kind=avatar` as a narrowing of their own items; only favourites change the default order.
#[test]
fn a_personal_view_keeps_the_avatar_body_filter() {
    let query = Query::parse("kind=avatar&avatar_support=all");
    for over in [Over::Favourites, Over::Recommendations] {
        let r = request(&query, over);
        assert!(matches!((r.view, r.bodies), (View::Favourites | View::ForYou, Some(Support::All))));
    }
    let r = request(&query, Over::Catalogue);
    assert!(matches!((r.view, r.bodies), (View::Avatars(Support::All), None)));
    assert!(matches!(request(&Query::parse(""), Over::Recommendations).sort, Sort::Relevant));
    assert!(matches!(request(&Query::parse("sort=newest"), Over::Favourites).sort, Sort::Newest));
}
