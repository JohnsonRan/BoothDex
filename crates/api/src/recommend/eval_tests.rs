//! Offline calibration of the For You ranking against a full catalogue (opt-in).
//!
//! Each synthetic history takes 40 seeds of weight 1 from the catalogue. It is ranked twice: on profile signals alone,
//! and with item vectors as `/me/recommendations` ranks it. Point it at a development catalogue, never at production:
//!
//! `RECOMMEND_EVAL_DATABASE_URL=postgres://postgres:dev@127.0.0.1:5432/catalogue cargo test -p api --release recommend::eval_tests -- --ignored --nocapture`

use std::sync::Arc;

use boothdex_core::embed::HalfVector;
use roaring::RoaringBitmap;
use rustc_hash::FxHashSet;
use tokio::sync::Semaphore;

use super::candidates::{Seed, UserProfile, cluster_top_avatars};
use super::cluster::{EmbeddedSeed, build_clusters, normalize};
use super::{hnsw, score};
use crate::catalog::{Catalog, Recommendations};
use crate::search_request::Adult;

/// One slice of a history: items for `avatar` (`None`: items with no avatar) in the leaf category, and how many.
type Part = (Option<&'static str>, &'static str, usize);

const DRESSES: &str = "clothing--outfit-dresses";
const CASUAL: &str = "clothing--outfit-casual-wear-comfy";
const HATS: &str = "avatar-accessories--hats-headwear";
const PROPS: &str = "world--downloadable-prop";

const HISTORIES: &[(&str, &[Part])] = &[
    ("manuka dresses", &[(Some("manuka"), DRESSES, 40)]),
    ("shinano hats", &[(Some("shinano"), HATS, 40)]),
    (
        "manuka dresses + shinano hats",
        &[(Some("manuka"), DRESSES, 20), (Some("shinano"), HATS, 20)],
    ),
    (
        "manuka dresses, casual, hats",
        &[
            (Some("manuka"), DRESSES, 14),
            (Some("manuka"), CASUAL, 13),
            (Some("manuka"), HATS, 13),
        ],
    ),
    ("world props", &[(None, PROPS, 40)]),
    (
        "manuka dresses + world props",
        &[(Some("manuka"), DRESSES, 28), (None, PROPS, 12)],
    ),
    (
        "world props + manuka dresses",
        &[(None, PROPS, 28), (Some("manuka"), DRESSES, 12)],
    ),
];

/// The share of the top `n` that fits one of the history's avatars, has no avatar, or fits none of them; the share in
/// one of its leaf categories and in one of their parents; the share that matches one slice in both its avatar (no
/// avatar for a `None` slice) and its leaf category; the number of shops.
struct Measure {
    fit: f32,
    universal: f32,
    misfit: f32,
    leaf: f32,
    parent: f32,
    joint: f32,
    shops: usize,
}

fn measure(catalog: &Catalog, top: &[u32], parts: &[Part]) -> Measure {
    let avatars: FxHashSet<&str> = parts.iter().filter_map(|p| p.0).collect();
    let leaves: FxHashSet<&str> = parts.iter().map(|p| p.1).collect();
    let parents: FxHashSet<&str> = leaves
        .iter()
        .map(|l| l.split_once("--").map_or(*l, |(p, _)| p))
        .collect();
    let share = |hit: &dyn Fn(u32) -> bool| {
        top.iter().filter(|&&d| hit(d)).count() as f32 / top.len().max(1) as f32
    };
    let avatar_names = |d: u32| {
        catalog
            .profile
            .avatars_of(d)
            .iter()
            .map(|&a| catalog.profile.avatar_name(a))
            .collect::<Vec<_>>()
    };
    let cat_names = |d: u32| {
        catalog
            .profile
            .cats_of(d)
            .iter()
            .map(|&c| catalog.profile.cat_name(c))
            .collect::<Vec<_>>()
    };
    Measure {
        fit: share(&|d| avatar_names(d).iter().any(|a| avatars.contains(a))),
        universal: share(&|d| avatar_names(d).is_empty()),
        misfit: share(&|d| {
            !avatar_names(d).is_empty() && !avatar_names(d).iter().any(|a| avatars.contains(a))
        }),
        leaf: share(&|d| cat_names(d).iter().any(|c| leaves.contains(c))),
        parent: share(&|d| cat_names(d).iter().any(|c| parents.contains(c))),
        joint: share(&|d| {
            let (avs, cats) = (avatar_names(d), cat_names(d));
            parts.iter().any(|&(a, leaf, _)| {
                cats.contains(&leaf) && a.map_or(avs.is_empty(), |a| avs.contains(&a))
            })
        }),
        shops: top
            .iter()
            .map(|&d| catalog.shop_of(d))
            .collect::<FxHashSet<_>>()
            .len(),
    }
}

/// `n` seeds from the slice, spread over the catalogue by a hash of the item id so reruns pick the same items.
fn pick(catalog: &Catalog, (avatar, leaf, n): Part, allowed: &RoaringBitmap) -> Vec<u32> {
    let mut docs = catalog.cats.get(leaf).cloned().unwrap_or_default() & allowed;
    match avatar {
        Some(a) => docs &= catalog.avatars.get(a).cloned().unwrap_or_default(),
        None => {
            docs = docs
                .iter()
                .filter(|&d| catalog.profile.avatars_of(d).is_empty())
                .collect()
        }
    }
    let mut docs: Vec<u32> = docs.iter().collect();
    docs.sort_unstable_by_key(|&d| {
        (catalog.ids[d as usize] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    });
    docs.truncate(n);
    assert_eq!(
        docs.len(),
        n,
        "the catalogue holds too few items for {avatar:?} in {leaf}"
    );
    docs
}

fn ordered(rec: &Recommendations) -> Vec<u32> {
    let mut docs: Vec<u32> = rec.docs.iter().collect();
    docs.sort_unstable_by(|a, b| rec.scores[b].total_cmp(&rec.scores[a]));
    docs
}

fn report(mode: &str, catalog: &Catalog, docs: &[u32], parts: &[Part]) {
    for n in [30, 100] {
        let m = measure(catalog, &docs[..docs.len().min(n)], parts);
        println!(
            "  {mode:<7} top{n:<3}  fit {:.2}  universal {:.2}  misfit {:.2}  leaf {:.2}  parent {:.2}  joint {:.2}  shops {}",
            m.fit, m.universal, m.misfit, m.leaf, m.parent, m.joint, m.shops
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a full catalogue database in RECOMMEND_EVAL_DATABASE_URL"]
async fn for_you_calibration_on_a_catalogue() {
    let Ok(url) = std::env::var("RECOMMEND_EVAL_DATABASE_URL") else {
        println!("RECOMMEND_EVAL_DATABASE_URL is not set; skipped");
        return;
    };
    let pool = sqlx::PgPool::connect(&url).await.unwrap();
    let snap = crate::snapshot::build_snapshot(&pool, 0, None, None)
        .await
        .unwrap();
    let catalog = &snap.catalog;
    let now = chrono::Utc::now().timestamp();
    let safe = catalog.allowed_adult(Adult::Safe, false);
    let fanout = Arc::new(Semaphore::new(4));

    for &(name, parts) in HISTORIES {
        let docs: Vec<u32> = parts
            .iter()
            .flat_map(|&part| pick(catalog, part, &safe))
            .collect();
        let seeds: Vec<Seed> = docs
            .iter()
            .map(|&doc| Seed {
                doc,
                item_id: catalog.ids[doc as usize],
                weight: 1.0,
            })
            .collect();
        let allowed = &safe - &docs.iter().copied().collect::<RoaringBitmap>();

        let ids: Vec<i64> = seeds.iter().map(|s| s.item_id).collect();
        let vectors: Vec<(i64, HalfVector)> = sqlx::query_as(
            "select id, embedding from items where id = any($1) and embedding is not null",
        )
        .bind(&ids)
        .fetch_all(&pool)
        .await
        .unwrap();
        let embedded: Vec<EmbeddedSeed> = vectors
            .into_iter()
            .filter_map(|(id, hv)| {
                let mut vector: Vec<f32> = hv.as_slice().iter().map(|x| x.to_f32()).collect();
                normalize(&mut vector).then(|| EmbeddedSeed {
                    doc: catalog.doc(id).unwrap(),
                    weight: 1.0,
                    vector,
                })
            })
            .collect();
        let clusters = build_clusters(&embedded);
        let cluster_avatars: Vec<Vec<String>> = clusters
            .iter()
            .map(|c| cluster_top_avatars(catalog, &c.docs, &[]))
            .collect();
        let hits = hnsw::retrieve_neighbours(
            &pool,
            catalog,
            &fanout,
            &clusters,
            &cluster_avatars,
            &allowed,
        )
        .await
        .unwrap();
        let neighbours: usize = hits.iter().map(Vec::len).sum();
        // without a neighbour the hybrid ranking falls back to profile signals and would be reported as hybrid
        assert!(
            neighbours > 0,
            "{name}: no vector neighbours; embed the catalogue first"
        );
        let shares: Vec<f32> = clusters.iter().map(|c| c.share).collect();

        let profile = UserProfile::build(catalog, &seeds, &[]);
        let recalled = profile.recall(catalog, &allowed, now);
        let signals = score::rank_with_profile(catalog, &profile, &recalled, &[], &[], now);
        let hybrid = score::rank_with_profile(catalog, &profile, &recalled, &shares, &hits, now);

        println!(
            "{name} ({} seeds with vectors, {} clusters, {neighbours} neighbours)",
            embedded.len(),
            clusters.len()
        );
        report("signals", catalog, &ordered(&signals), parts);
        report("hybrid", catalog, &ordered(&hybrid), parts);
    }
}
