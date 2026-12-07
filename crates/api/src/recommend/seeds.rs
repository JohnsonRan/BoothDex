//! The history a recommendation starts from: favourites and views, weighted by age, as profile seeds.

use boothdex_core::embed::HalfVector;
use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;
use sqlx::PgPool;

use super::candidates::Seed;
use super::cluster::{self, EmbeddedSeed};
use crate::catalog::Catalog;

const MAX_SEEDS: usize = 60;

pub(super) type SeedRow = (i64, Option<i64>, bool, Option<HalfVector>);

pub(super) fn seed_weight(at: Option<i64>, is_fav: bool, now: i64) -> f32 {
    let age_days = ((now - at.unwrap_or(now)).max(0) as f32) / 86_400.0;
    if is_fav {
        3.0 * (0.5_f32.powf(age_days / 45.0)).max(0.2)
    } else {
        1.0 * (0.5_f32.powf(age_days / 14.0)).max(0.15)
    }
}

pub(super) fn build_seeds(
    catalog: &Catalog,
    rows: Vec<SeedRow>,
    now: i64,
) -> (Vec<Seed>, RoaringBitmap, Vec<EmbeddedSeed>) {
    let mut excluded = RoaringBitmap::new();
    let mut by_doc: FxHashMap<u32, (i64, Option<f32>, Option<f32>)> = FxHashMap::default();
    let mut raw_vectors: FxHashMap<i64, HalfVector> = FxHashMap::default();

    for (item_id, at, is_fav, emb) in rows {
        let Some(doc) = catalog.doc(item_id) else {
            continue;
        };
        excluded.insert(doc);
        let w = seed_weight(at, is_fav, now);
        let entry = by_doc.entry(doc).or_insert((item_id, None, None));
        if is_fav {
            entry.1 = Some(entry.1.map_or(w, |cur| cur.max(w)));
        } else {
            entry.2 = Some(entry.2.map_or(w, |cur| cur.max(w)));
        }
        if let Some(hv) = emb {
            raw_vectors.entry(item_id).or_insert(hv);
        }
    }

    let mut seeds: Vec<Seed> = by_doc
        .into_iter()
        .map(|(doc, (item_id, fav, view))| {
            let weight = match (fav, view) {
                (Some(f), Some(v)) => f + 0.5 * v,
                (Some(f), None) => f,
                (None, Some(v)) => v,
                (None, None) => 0.0,
            };
            Seed {
                doc,
                item_id,
                weight,
            }
        })
        .collect();
    seeds.sort_unstable_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then(b.item_id.cmp(&a.item_id))
    });
    seeds.truncate(MAX_SEEDS);

    let embedded_seeds: Vec<EmbeddedSeed> = seeds
        .iter()
        .filter_map(|seed| {
            let hv = raw_vectors.remove(&seed.item_id)?;
            let mut vector: Vec<f32> = hv.as_slice().iter().map(|x| x.to_f32()).collect();
            cluster::normalize(&mut vector).then_some(EmbeddedSeed {
                doc: seed.doc,
                weight: seed.weight,
                vector,
            })
        })
        .collect();
    (seeds, excluded, embedded_seeds)
}

/// The account's favourites and its latest 500 views; the 80 newest of each carry their item vector.
pub(super) async fn load(pool: &PgPool, user_id: i64) -> Result<Vec<SeedRow>, sqlx::Error> {
    sqlx::query_as(
        "with raw as (
           (select item_id, extract(epoch from created_at)::bigint as at, true as is_fav,
                   row_number() over (order by created_at desc) as rn
            from favourites where user_id = $1)
           union all
           (select item_id, extract(epoch from viewed_at)::bigint as at, false as is_fav,
                   row_number() over (order by viewed_at desc) as rn
            from item_views where user_id = $1 order by viewed_at desc limit 500)
         )
         select r.item_id, r.at, r.is_fav,
                case when r.rn <= 80 then i.embedding end as embedding
         from raw r
         left join items i on r.rn <= 80 and i.id = r.item_id and i.embedding is not null",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}
