use boothdex_core::embed::{DIMS, HalfVector};
use roaring::RoaringBitmap;

use super::candidates::Seed;
use super::cluster::{EmbeddedSeed, build_clusters, normalize};
use super::score::rank;
use super::seeds::{build_seeds, seed_weight};
use crate::catalog::{Catalog, DocInput, Recommendations, Scope};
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
    let safe_rec = rank(&catalog, &seeds, &[], &[], &[], &safe_allowed, now);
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
    let adult_rec = rank(&catalog, &seeds, &[], &[], &[], &adult_allowed, now);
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
        &[],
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
        super::candidates::UserProfile::build(&catalog, &seeds, &[])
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

fn fits(id: i64, shop: &str, avatars: &[&str], leaf: &str, likes: i32) -> DocInput {
    let mut d = doc(id, shop);
    d.avatars = avatars.iter().map(|&a| a.into()).collect();
    d.categories = vec![(leaf.into(), true)];
    d.likes = likes;
    d
}

fn slugs(names: &[&str]) -> Vec<String> {
    names.iter().map(|&n| n.into()).collect()
}

fn seeds_of(catalog: &Catalog, ids: &[i64]) -> Vec<Seed> {
    ids.iter()
        .map(|&id| Seed {
            doc: catalog.doc(id).unwrap(),
            item_id: id,
            weight: 1.0,
        })
        .collect()
}

/// Item ids of `rec`, best first.
fn ranked_ids(catalog: &Catalog, rec: &Recommendations) -> Vec<i64> {
    let mut docs: Vec<(u32, f32)> = rec.scores.iter().map(|(&d, &s)| (d, s)).collect();
    docs.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    docs.into_iter()
        .map(|(d, _)| catalog.ids[d as usize])
        .collect()
}

/// Without a history, the owned avatars alone pick the items: each owned avatar, no other avatar, no item without an
/// avatar and no avatar body, with shops spread.
#[test]
fn cold_start_recommends_only_owned_avatar_items_with_shops_spread() {
    let now = 1_700_000_000i64;
    let mut docs: Vec<DocInput> = (1..=10)
        .map(|id| fits(id, "mono", &["shinano"], "hair", 900))
        .collect();
    docs.extend((11..=20).map(|id| fits(id, &format!("s{id}"), &["shinano"], "hair", 100)));
    docs.extend((21..=25).map(|id| fits(id, &format!("s{id}"), &["manuka"], "shoes", 100)));
    docs.extend((26..=30).map(|id| fits(id, &format!("s{id}"), &["karin"], "hair", 5_000)));
    docs.extend((31..=33).map(|id| fits(id, &format!("s{id}"), &[], "hair", 5_000)));
    let mut body = fits(34, "body", &["shinano"], "hair", 5_000);
    body.booth_category = Some("3D Characters".into());
    docs.push(body);
    let catalog = Catalog::build(docs, now, None).unwrap();
    let allowed = catalog.allowed_adult(Adult::Safe, false);
    let owned = slugs(&["shinano", "manuka", "gone"]);

    let rec = rank(&catalog, &[], &owned, &[], &[], &allowed, now);
    let ids = ranked_ids(&catalog, &rec);
    let mut expected: Vec<i64> = (1..=25).collect();
    let mut got = ids.clone();
    got.sort_unstable();
    expected.sort_unstable();
    assert_eq!(got, expected, "only owned avatar items: {ids:?}");
    let mono_top10 = ids.iter().take(10).filter(|&&id| id <= 10).count();
    assert!(mono_top10 <= 2, "one shop leads the top: {ids:?}");

    // an avatar the catalogue no longer lists, or owned avatars without an allowed item, recommend nothing
    assert!(
        rank(&catalog, &[], &slugs(&["gone"]), &[], &[], &allowed, now)
            .docs
            .is_empty()
    );
    let none_owned = &allowed - &catalog.docs_for(&(1..=25).collect::<Vec<_>>());
    assert!(
        rank(&catalog, &[], &owned, &[], &[], &none_owned, now)
            .docs
            .is_empty()
    );
}

/// With a history, an owned avatar outranks a browsed one the account does not own, browsing an owned avatar adds to
/// it, and a browsed avatar still beats one neither browsed nor owned.
#[test]
fn owned_avatars_lead_the_avatar_score_of_a_history() {
    let now = 1_700_000_000i64;
    let mut docs = vec![
        fits(1, "seed", &["airi"], "hair", 10),
        fits(2, "seed", &["karin"], "hair", 10),
        fits(3, "seed", &["karin"], "hair", 10),
        fits(4, "seed", &["karin"], "hair", 10),
    ];
    for (id, avatar) in [(11, "airi"), (12, "bell"), (13, "karin"), (14, "lime")] {
        docs.push(fits(id, &format!("s{id}"), &[avatar], "hair", 10));
    }
    let catalog = Catalog::build(docs, now, None).unwrap();
    let seeds = seeds_of(&catalog, &[1, 2, 3, 4]);
    let profile =
        super::candidates::UserProfile::build(&catalog, &seeds, &slugs(&["bell", "airi"]));
    let score = |id: i64| profile.struct_score(&catalog, catalog.doc(id).unwrap(), now);
    let avatar_part = |id: i64| (score(id) - score(14)) / 0.35;

    // browsed and owned 1.0, owned 0.85, browsed most but not owned 0.6, neither 0
    for (id, aff) in [(11, 1.0), (12, 0.85), (13, 0.6)] {
        assert!(
            (avatar_part(id) - aff).abs() < 1e-4,
            "item {id}: {}",
            avatar_part(id)
        );
    }

    // without owned avatars the history's avatar weights rank as before
    let plain = super::candidates::UserProfile::build(&catalog, &seeds, &[]);
    let plain_score = |id: i64| plain.struct_score(&catalog, catalog.doc(id).unwrap(), now);
    assert!(plain_score(13) > plain_score(11) && plain_score(11) > plain_score(12));
    assert!((plain_score(12) - plain_score(14)).abs() < 1e-6);
}

/// Owned avatars past the three strongest still recall their items in the history's main category, although the
/// strongest avatar's trending items would fill the pool.
#[test]
fn every_owned_avatar_is_recalled_in_the_main_category() {
    let now = 1_700_000_000i64;
    let mut docs: Vec<DocInput> = (1..=300)
        .map(|id| fits(id, &format!("a{}", id % 50), &["a-main"], "hair", 100))
        .collect();
    for (id, avatar) in [
        (401, "b-own"),
        (402, "c-own"),
        (403, "d-own"),
        (404, "e-own"),
    ] {
        docs.push(fits(id, &format!("s{id}"), &[avatar], "hair", 1));
    }
    docs.extend((501..=800).map(|id| fits(id, &format!("f{}", id % 50), &["far"], "shoes", 1_000)));
    let catalog = Catalog::build(docs, now, None).unwrap();
    let seeds = seeds_of(&catalog, &[1, 2, 3]);
    let allowed = catalog.allowed_adult(Adult::Safe, false) - catalog.docs_for(&[1, 2, 3]);
    let owned = slugs(&["a-main", "b-own", "c-own", "d-own", "e-own"]);
    let recalled = |owned: &[String]| -> Vec<i64> {
        super::candidates::UserProfile::build(&catalog, &seeds, owned)
            .recall(&catalog, &allowed, now)
            .into_iter()
            .map(|d| catalog.ids[d as usize])
            .collect()
    };

    let with_owned = recalled(&owned);
    for id in 401..=404 {
        assert!(with_owned.contains(&id), "owned item {id} missing");
    }
    // the same history without owned avatars does not reach them
    let without = recalled(&[]);
    assert!((401..=404).all(|id| !without.contains(&id)), "{without:?}");
}

/// A history without avatar items keeps universal items first and its recall unscoped, whatever the account owns.
#[test]
fn owned_avatars_do_not_take_over_a_history_without_avatar_items() {
    let now = 1_700_000_000i64;
    let mut docs: Vec<DocInput> = (1..=5)
        .map(|id| fits(id, "seed", &[], "world--prop", 10))
        .collect();
    docs.push(fits(6, "s6", &[], "world--prop", 10));
    docs.push(fits(7, "s7", &["shinano"], "world--prop", 10));
    docs.extend((101..=400).map(|id| fits(id, &format!("h{}", id % 50), &["shinano"], "hair", 10)));
    docs.extend((501..=800).map(|id| fits(id, &format!("m{}", id % 50), &[], "music", 1_000)));
    let catalog = Catalog::build(docs, now, None).unwrap();
    let seeds = seeds_of(&catalog, &[1, 2, 3]);
    let allowed = catalog.allowed_adult(Adult::Safe, false) - catalog.docs_for(&[1, 2, 3]);
    let owned = slugs(&["shinano"]);

    let profile = super::candidates::UserProfile::build(&catalog, &seeds, &owned);
    let score = |id: i64| profile.struct_score(&catalog, catalog.doc(id).unwrap(), now);
    assert!(
        score(6) > score(7),
        "universal {} owned {}",
        score(6),
        score(7)
    );

    let recall = |owned: &[String]| -> RoaringBitmap {
        super::candidates::UserProfile::build(&catalog, &seeds, owned)
            .recall(&catalog, &allowed, now)
            .into_iter()
            .collect()
    };
    let with_owned = recall(&owned);
    assert_eq!(with_owned, recall(&[]));
    assert!(with_owned.contains(catalog.doc(501).unwrap()));
    assert!(!with_owned.contains(catalog.doc(101).unwrap()));
}

/// A cluster's scoped search takes up to three eligible owned avatars, the cluster's own first, then in registration
/// order, and none for a cluster without avatar items.
#[test]
fn cluster_scope_prefers_owned_avatars() {
    let now = 1_700_000_000i64;
    let docs = vec![
        fits(1, "s", &["c-own"], "hair", 10),
        fits(2, "s", &["c-own"], "hair", 10),
        fits(3, "s", &["b-own"], "hair", 10),
        fits(4, "s", &["d-own"], "hair", 10),
        fits(5, "s", &["e-own"], "hair", 10),
        fits(6, "s", &["other"], "hair", 10),
        fits(7, "s", &[], "world--prop", 10),
    ];
    let catalog = Catalog::build(docs, now, None).unwrap();
    let cluster = |ids: &[i64]| -> Vec<(u32, f32)> {
        ids.iter()
            .map(|&id| (catalog.doc(id).unwrap(), 1.0))
            .collect()
    };
    let top = |ids: &[i64], owned: &[&str]| {
        super::candidates::cluster_top_avatars_with_min(&catalog, &cluster(ids), &slugs(owned), 1)
    };

    assert!(top(&[7], &["c-own"]).is_empty());
    assert_eq!(
        top(&[1, 2, 3, 6], &["e-own", "b-own", "gone", "c-own", "d-own"]),
        ["c-own", "b-own", "e-own"]
    );
    // without an owned avatar in the catalogue, the cluster's own avatars
    assert_eq!(top(&[1, 2, 3, 6], &["gone"]), ["c-own", "b-own", "other"]);
    // with the production HNSW cutoff, owned avatars below it fall back to the cluster's history
    assert_eq!(
        super::candidates::cluster_top_avatars(
            &catalog,
            &cluster(&[1, 2, 3, 6]),
            &slugs(&["e-own", "b-own", "c-own", "d-own"]),
        ),
        ["c-own", "b-own", "other"]
    );
}

/// Niche owned avatars below the scoped HNSW cutoff neither disable the cluster's history scope nor consume a slot.
#[test]
fn cluster_scope_ignores_niche_owned_avatars_below_cutoff() {
    let now = 1_700_000_000i64;
    let mut docs = Vec::new();
    docs.extend((1..=5).map(|id| fits(id, "s", &["manuka"], "hair", 10)));
    docs.extend((11..=14).map(|id| fits(id, "s", &["c-pop"], "hair", 10)));
    docs.extend((21..=23).map(|id| fits(id, "s", &["b-pop"], "hair", 10)));
    docs.extend((31..=33).map(|id| fits(id, "s", &["d-pop"], "hair", 10)));
    docs.extend((41..=43).map(|id| fits(id, "s", &["e-pop"], "hair", 10)));
    docs.push(fits(51, "s", &["epbopo"], "hair", 10));
    docs.extend((52..=53).map(|id| fits(id, "s", &["other-niche"], "hair", 10)));
    docs.push(fits(60, "s", &[], "world--prop", 10));
    let catalog = Catalog::build(docs, now, None).unwrap();
    let cluster = |items: &[(i64, f32)]| -> Vec<(u32, f32)> {
        items
            .iter()
            .map(|&(id, w)| (catalog.doc(id).unwrap(), w))
            .collect()
    };

    // owning only niche avatars below min_items falls back to the cluster's eligible history avatar
    let manuka_cluster = cluster(&[(1, 1.0), (2, 1.0), (3, 1.0)]);
    assert_eq!(
        super::candidates::cluster_top_avatars_with_min(
            &catalog,
            &manuka_cluster,
            &slugs(&["epbopo"]),
            3,
        ),
        ["manuka"]
    );
    assert_eq!(
        super::candidates::cluster_top_avatars_with_min(
            &catalog,
            &manuka_cluster,
            &slugs(&["epbopo", "other-niche"]),
            3,
        ),
        ["manuka"]
    );

    // owning both niche and popular avatars selects up to 3 popular ones; niche avatars do not consume a slot
    let mixed_cluster = cluster(&[(51, 3.0), (11, 1.0), (12, 1.0), (21, 1.0)]);
    assert_eq!(
        super::candidates::cluster_top_avatars_with_min(
            &catalog,
            &mixed_cluster,
            &slugs(&["epbopo", "e-pop", "other-niche", "b-pop", "c-pop", "d-pop"]),
            3,
        ),
        ["c-pop", "b-pop", "e-pop"]
    );

    // a non-avatar cluster still returns empty even with eligible owned avatars
    assert!(
        super::candidates::cluster_top_avatars_with_min(
            &catalog,
            &cluster(&[(60, 1.0)]),
            &slugs(&["c-pop", "epbopo"]),
            3,
        )
        .is_empty()
    );
}
