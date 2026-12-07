use boothdex_core::embed::{DIMS, HalfVector};

use super::candidates::Seed;
use super::cluster::{EmbeddedSeed, build_clusters, normalize};
use super::score::rank;
use super::*;
use crate::catalog::{Catalog, DocInput, Scope};
use crate::search_request::Adult;

pub(super) fn doc(id: i64, shop: &str) -> DocInput {
    DocInput {
        id,
        title: format!("Item {id}"),
        titles_translated: vec![],
        title_zh: None,
        title_is_zh: false,
        title_languages: 0b0111,
        bio: String::new(),
        author: shop.into(),
        booth_category: Some("3D Clothing".into()),
        price: Some(1000),
        likes: 10,
        published: Some(1_700_000_000),
        is_adult: false,
        rating: Some("SFW".into()),
        features: vec![],
        avatars: vec![],
        categories: vec![],
        booth_tags: vec![],
        smart_tags: vec![],
        supported: false,
        gender: None,
        relisted: false,
    }
}

pub(super) fn unit(idx: usize) -> Vec<f32> {
    let mut v = vec![0.0; DIMS];
    v[idx] = 1.0;
    v
}

#[test]
fn weighting_time_decay_and_seed_dedup() {
    let docs: Vec<DocInput> = (1..=4).map(|id| doc(id, "s")).collect();
    let catalog = Catalog::build(docs, 0, None).unwrap();
    let now = 1_700_000_000i64;
    let day = 86_400i64;

    let fav = seed_weight(Some(now), true, now);
    let recent_view = seed_weight(Some(now), false, now);
    let old_view = seed_weight(Some(now - 30 * day), false, now);
    assert!(fav > recent_view && recent_view > old_view);

    let rows = vec![
        (
            1,
            Some(now),
            true,
            Some(HalfVector::from_f32_slice(&unit(0))),
        ),
        (1, Some(now), false, None),
        (2, Some(now), false, None),
        (3, Some(now - 30 * day), false, None),
        (
            999,
            Some(now),
            true,
            Some(HalfVector::from_f32_slice(&unit(1))),
        ),
    ];
    let (seeds, excluded, embedded) = build_seeds(&catalog, rows, now);
    assert_eq!(
        seeds.iter().map(|s| s.item_id).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!((seeds[0].weight - (fav + 0.5 * recent_view)).abs() < 1e-4);
    assert_eq!(excluded.len(), 3);
    assert_eq!(embedded.len(), 1);
    assert_eq!(embedded[0].doc, catalog.doc(1).unwrap());
}

#[test]
fn clustering_splits_orthogonal_interests_and_skips_degenerate_vectors() {
    let mut bad = vec![0.0; DIMS];
    assert!(!normalize(&mut bad));
    assert!(!normalize(&mut [1.0; 10]));

    let single = [
        EmbeddedSeed {
            doc: 0,
            weight: 3.0,
            vector: unit(0),
        },
        EmbeddedSeed {
            doc: 1,
            weight: 1.0,
            vector: unit(0),
        },
    ];
    let one = build_clusters(&single);
    assert_eq!(one.len(), 1);
    assert!((one[0].share - 1.0).abs() < 1e-5);

    let multi = [
        EmbeddedSeed {
            doc: 0,
            weight: 4.0,
            vector: unit(0),
        },
        EmbeddedSeed {
            doc: 1,
            weight: 2.0,
            vector: unit(1),
        },
        EmbeddedSeed {
            doc: 2,
            weight: 1.0,
            vector: unit(2),
        },
    ];
    let clusters = build_clusters(&multi);
    assert_eq!(clusters.len(), 3);
    assert!(clusters[0].weight > clusters[1].weight && clusters[1].weight > clusters[2].weight);
}

#[test]
fn structured_fallback_ranks_matches_excludes_seen_and_respects_adult_and_bodies() {
    let now = 1_700_000_000i64;
    let mut docs = Vec::new();
    // 1: seen seed (Shinano hair)
    let mut s1 = doc(1, "shop-seed");
    s1.avatars = vec!["shinano".into()];
    s1.categories = vec![("hair".into(), true)];
    s1.booth_tags = vec!["bob".into()];
    docs.push(s1);
    // 2: unseen matching item
    let mut m = doc(2, "shop-other");
    m.avatars = vec!["shinano".into()];
    m.categories = vec![("hair".into(), true)];
    m.booth_tags = vec!["bob".into()];
    docs.push(m);
    // 3: unseen universal item (no avatar)
    let mut u = doc(3, "shop-uni");
    u.categories = vec![("hair".into(), true)];
    docs.push(u);
    // 4: unrelated item (Manuka shoes)
    let mut x = doc(4, "shop-far");
    x.avatars = vec!["manuka".into()];
    x.categories = vec![("shoes".into(), true)];
    x.booth_tags = vec!["boots".into()];
    docs.push(x);
    // 5: NSFW matching item
    let mut nsfw = doc(5, "shop-nsfw");
    nsfw.avatars = vec!["shinano".into()];
    nsfw.categories = vec![("hair".into(), true)];
    nsfw.booth_tags = vec!["bob".into()];
    nsfw.is_adult = true;
    docs.push(nsfw);
    // 6: avatar body item
    let mut body = doc(6, "shop-body");
    body.booth_category = Some("3D Characters".into());
    docs.push(body);

    let catalog = Catalog::build(docs, now, None).unwrap();
    let d1 = catalog.doc(1).unwrap();
    let seeds = vec![Seed {
        doc: d1,
        item_id: 1,
        weight: 3.0,
    }];

    let safe_allowed = catalog.allowed_adult(Adult::Safe, false) - catalog.docs_for(&[1]);
    let safe_rec = rank(&catalog, &seeds, &[], &[], &safe_allowed, now);
    let r = catalog
        .search(
            &crate::search_request::request("view=recommendations&per_page=20"),
            now,
            Some(Scope::ForYou(&safe_rec)),
            None,
            None,
            false,
        )
        .unwrap();
    assert!(!r.ids.contains(&1) && !r.ids.contains(&5) && !r.ids.contains(&6));
    assert_eq!(r.ids[0], 2);
    assert!(r.ids.iter().position(|&id| id == 3) < r.ids.iter().position(|&id| id == 4));

    let adult_allowed = catalog.allowed_adult(Adult::Include, true) - catalog.docs_for(&[1]);
    let adult_rec = rank(&catalog, &seeds, &[], &[], &adult_allowed, now);
    let r_all = catalog
        .search(
            &crate::search_request::request("view=recommendations&content_rating=all&per_page=20"),
            now,
            Some(Scope::ForYou(&adult_rec)),
            None,
            None,
            false,
        )
        .unwrap();
    assert!(r_all.ids.contains(&5) && r_all.ids.contains(&6));

    let no_scope = catalog
        .search(
            &crate::search_request::request("view=recommendations&per_page=20"),
            now,
            None,
            None,
            None,
            false,
        )
        .unwrap();
    assert_eq!(no_scope.count, 0);
    assert!(no_scope.ids.is_empty());
}

#[test]
fn shop_diversity_and_cluster_balance_hold_and_small_catalogues_fill() {
    let now = 1_700_000_000i64;
    let mut docs = Vec::new();
    let mut seed1 = doc(1, "seed-a");
    seed1.booth_tags = vec!["alpha".into()];
    docs.push(seed1);
    let mut seed2 = doc(2, "seed-b");
    seed2.booth_tags = vec!["beta".into()];
    docs.push(seed2);

    // 30 items from one spammy shop in cluster 0, plus 15 varied items in cluster 0 and 15 in cluster 1
    for i in 10..40 {
        let mut d = doc(i, "mono-shop");
        d.likes = 500;
        d.booth_tags = vec!["alpha".into()];
        docs.push(d);
    }
    for i in 40..55 {
        let mut d = doc(i, &format!("alt-{i}"));
        d.booth_tags = vec!["alpha".into()];
        docs.push(d);
    }
    for i in 55..70 {
        let mut d = doc(i, &format!("c2-{i}"));
        d.booth_tags = vec!["beta".into()];
        docs.push(d);
    }

    let catalog = Catalog::build(docs, now, None).unwrap();
    let seeds = vec![
        Seed {
            doc: catalog.doc(1).unwrap(),
            item_id: 1,
            weight: 4.0,
        },
        Seed {
            doc: catalog.doc(2).unwrap(),
            item_id: 2,
            weight: 2.0,
        },
    ];
    let allowed = catalog.allowed_adult(Adult::Safe, false) - catalog.docs_for(&[1, 2]);
    let c0_hits: Vec<(u32, f32)> = (10..40)
        .map(|id| (catalog.doc(id).unwrap(), 0.95 - (id - 10) as f32 * 0.002))
        .collect();
    let c1_hits: Vec<(u32, f32)> = (55..70)
        .map(|id| (catalog.doc(id).unwrap(), 0.90 - (id - 55) as f32 * 0.002))
        .collect();

    let rec = rank(
        &catalog,
        &seeds,
        &[0.7, 0.3],
        &[c0_hits, c1_hits],
        &allowed,
        now,
    );
    let ordered = catalog
        .search(
            &crate::search_request::request("view=recommendations&per_page=100"),
            now,
            Some(Scope::ForYou(&rec)),
            None,
            None,
            false,
        )
        .unwrap()
        .ids;

    // Small catalogue still keeps every eligible candidate when below MAX_POOL
    assert_eq!(ordered.len(), 60);
    // Top 30 caps mono-shop to <= 2
    let mono_top30 = ordered
        .iter()
        .take(30)
        .filter(|&&id| (10..40).contains(&id))
        .count();
    assert!(
        mono_top30 <= 2,
        "expected <= 2 from mono-shop in top 30, got {mono_top30}"
    );
    // Secondary cluster (55..70) appears well inside top 20
    let c2_top20 = ordered
        .iter()
        .take(20)
        .filter(|&&id| (55..70).contains(&id))
        .count();
    assert!(
        c2_top20 >= 3,
        "expected secondary cluster representation in top 20, got {c2_top20}"
    );
}

/// The structured profile follows the history's main avatar, its subcategory and its specific tags, not tag volume
/// or tags that restate the avatar.
#[test]
fn structured_score_follows_avatar_subcategory_and_specific_tags() {
    let now = 1_700_000_000i64;
    let cats = |leaf: &str| {
        vec![
            (leaf.to_owned(), true),
            (leaf.split_once("--").unwrap().0.to_owned(), true),
        ]
    };
    let item = |id: i64, avatars: &[&str], leaf: &str, tags: &[&str]| {
        let mut d = doc(id, &format!("shop-{id}"));
        d.avatars = avatars.iter().map(|&a| a.into()).collect();
        d.categories = cats(leaf);
        d.booth_tags = tags.iter().map(|&t| t.into()).collect();
        d
    };
    const DRESS: &str = "clothing--outfit-dresses";
    const HATS: &str = "avatar-accessories--hats-headwear";
    let mut stuffed = item(14, &["manuka"], DRESS, &["ニット"]);
    stuffed.booth_tags.extend((0..20).map(|i| format!("x{i}")));
    // a Manuka dress history of multi-avatar items (1-3); Shinano fits one of them. Item 4 is item 3 as a hat.
    let mut docs = vec![
        item(
            1,
            &["manuka", "shinano", "kikyo", "moe"],
            DRESS,
            &["マヌカ", "ニット"],
        ),
        item(
            2,
            &["manuka", "kikyo", "lime", "moe"],
            DRESS,
            &["マヌカ", "ニット"],
        ),
        item(
            3,
            &["manuka", "chiffon", "lime", "rurune"],
            DRESS,
            &["マヌカ", "ニット"],
        ),
        item(
            4,
            &["manuka", "chiffon", "lime", "rurune"],
            HATS,
            &["マヌカ", "ニット"],
        ),
        item(10, &["manuka"], DRESS, &["ニット"]),
        item(
            11,
            &["manuka"],
            "clothing--outfit-casual-wear-comfy",
            &["ニット"],
        ),
        item(12, &["manuka"], HATS, &["ニット"]),
        item(13, &["karin"], DRESS, &["ニット"]),
        stuffed,
        item(15, &["manuka"], DRESS, &["マヌカ"]),
        item(16, &[], DRESS, &["ニット"]),
    ];
    // fillers keep the shared tags under the broad-tag share
    docs.extend((100..170).map(|id| doc(id, "filler")));
    let mut catalog = Catalog::build(docs, now, None).unwrap();
    catalog.profile.drop_tags(|t| t == "マヌカ", |_| false);
    catalog.profile.mark_parent_cats(|c| !c.contains("--"));

    let history = |ids: [i64; 3]| {
        let seeds: Vec<Seed> = ids
            .map(|id| Seed {
                doc: catalog.doc(id).unwrap(),
                item_id: id,
                weight: 1.0,
            })
            .into();
        super::candidates::UserProfile::build(&catalog, &seeds)
    };
    let profile = history([1, 2, 3]);
    let score = |id: i64| profile.struct_score(&catalog, catalog.doc(id).unwrap(), now);

    // the avatar every seed fits counts fully, although each seed lists four
    assert!(
        score(10) - score(13) > 0.3,
        "fit {} misfit {}",
        score(10),
        score(13)
    );
    // a sibling subcategory is half a match, another parent category none
    assert!(
        score(10) > score(11) && score(11) > score(12),
        "{} {} {}",
        score(10),
        score(11),
        score(12)
    );
    // the main subcategory of a broader history (a hat instead of a third dress) still matches fully
    let broad = history([1, 2, 4]).struct_score(&catalog, catalog.doc(10).unwrap(), now);
    assert!(
        (broad - score(10)).abs() < 1e-6,
        "broad {broad} narrow {}",
        score(10)
    );
    // twenty extra tags do not match by volume
    assert!(score(10) > score(14), "{} {}", score(10), score(14));
    // a tag that restates the avatar adds nothing
    assert!(score(10) > score(15), "{} {}", score(10), score(15));
    // an item without an avatar fits any avatar: half a match for a history of avatar items
    assert!(
        score(10) - score(16) > 0.1 && score(16) - score(13) > 0.1,
        "fit {} universal {} misfit {}",
        score(10),
        score(16),
        score(13)
    );
}
