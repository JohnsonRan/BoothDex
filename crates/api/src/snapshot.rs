//! The in-memory catalogue snapshot: built from PostgreSQL at startup, rebuilt when the worker bumps
//! catalog_meta.version, and swapped in atomically while the old one keeps serving.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::AppState;
use crate::catalog::Catalog;
use crate::db;
use crate::related::{AvatarNames, Related, TagCentroids, TagLabels};
use crate::tag_words::{TagRow, TagWords};
use crate::text::{TYPO_MIN, fold, fold_width, one_typo};

/// Model slugs read from a query, each with the query words it was read from, as typed (`Lookup::split_names`).
pub(crate) type Names<'q> = Vec<(String, Vec<&'q str>)>;

/// Name lookup for sidebar pickers and the command palette.
pub(crate) struct Lookup(Vec<(Vec<String>, Value, u64)>);

impl Lookup {
    /// Splits model names out of a search ("shinano short hair" -> "short hair" + [shinano]); a name is a whole
    /// word (or two) equal to a model's slug, name in any language or alias, at least 3 characters. Each slug comes with
    /// the query words it was read from, as typed (the site marks those tokens); a name repeated in a row is one
    /// entry, with the first one's words.
    ///
    /// A word that is not a name, and not a word the catalogue knows (`known`), is also read as the one model whose
    /// Latin name it misspells by one typo, as the text search allows ("shinnano" -> shinano); the last value lists
    /// those words, as typed.
    pub(crate) fn split_names<'q>(
        &self,
        q: &'q str,
        known: impl Fn(&str) -> bool,
    ) -> (String, Names<'q>, Vec<&'q str>) {
        let words: Vec<&str> = q.split_whitespace().collect();
        let slug = |e: &(Vec<String>, Value, u64)| e.1["slug"].as_str().map(str::to_owned);
        let slug_of = |w: &str| {
            let w = fold_width(w);
            if w.chars().count() < 3 {
                return None;
            }
            // a name two models share ("mio") names neither
            let mut named = self
                .0
                .iter()
                .filter(|(keys, _, _)| keys.contains(&w))
                .filter_map(slug);
            let first = named.next()?;
            named.all(|s| s == first).then_some(first)
        };
        let latin = |w: &str| w.len() >= TYPO_MIN && w.bytes().all(|b| b.is_ascii_lowercase());
        let misspelt = |w: &str| {
            let w = fold_width(w);
            if !latin(&w) || known(&w) {
                return None;
            }
            let mut near = self
                .0
                .iter()
                .filter(|(keys, _, _)| keys.iter().any(|k| latin(k) && one_typo(k, &w)))
                .filter_map(slug);
            let first = near.next()?;
            near.all(|s| s == first).then_some(first)
        };
        let (mut rest, mut slugs, mut typos, mut i) = (Vec::new(), Vec::new(), Vec::new(), 0);
        while i < words.len() {
            if let Some(slug) = words
                .get(i + 1)
                .and_then(|next| slug_of(&format!("{} {next}", words[i])))
            {
                slugs.push((slug, words[i..i + 2].to_vec()));
                i += 2;
                continue;
            }
            if let Some(slug) = slug_of(words[i]) {
                slugs.push((slug, vec![words[i]]));
            } else if let Some(slug) = misspelt(words[i]) {
                // a name repeated in a row is kept as its first spelling (below): a dropped misspelling is no typo
                if slugs.last().is_none_or(|(s, _)| *s != slug) {
                    typos.push(words[i]);
                }
                slugs.push((slug, vec![words[i]]));
            } else {
                rest.push(words[i]);
            }
            i += 1;
        }
        slugs.dedup_by(|b, a| a.0 == b.0);
        (rest.join(" "), slugs, typos)
    }

    pub(crate) fn new(mut entries: Vec<(Vec<String>, Value, u64)>) -> Self {
        entries.retain(|e| e.2 > 0);
        for e in &mut entries {
            e.0.iter_mut().for_each(|s| *s = fold_width(s));
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.2));
        Self(entries)
    }

    /// The entry whose `slug` is `slug`.
    pub(crate) fn by_slug(&self, slug: &str) -> Option<&Value> {
        self.0.iter().map(|(_, v, _)| v).find(|v| v["slug"] == slug)
    }

    /// The entries one of whose names contains `q`, most items first, from `offset` on.
    pub(crate) fn find(&self, q: &str, offset: usize, limit: usize) -> Value {
        let q = fold_width(q);
        let items: Vec<Value> = self
            .0
            .iter()
            .filter(|(keys, _, _)| q.is_empty() || keys.iter().any(|k| k.contains(&q)))
            .skip(offset)
            .take(limit)
            .map(|(_, v, n)| {
                let mut v = v.clone();
                v["item_count"] = json!(n);
                v
            })
            .collect();
        json!({ "items": items })
    }
}

/// Search texts that name one smart category, without spaces and folded (`text::fold`) ("shorthair", "ショート" -> hair--short):
/// a parent's name, a child's name when no other child shares it, or child and parent names together
/// in either order, per language.
pub(crate) fn category_phrases(categories: &Value) -> HashMap<String, String> {
    let norm = |s: &str| fold(&s.split_whitespace().collect::<String>());
    let langs = ["en", "ja", "ko", "zh"];
    let parents = categories.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut child_names: HashMap<String, Vec<String>> = HashMap::new();
    let mut out = HashMap::new();
    for p in parents {
        let slug = p["slug"].as_str().unwrap_or_default();
        for l in langs {
            let Some(pn) = p[l].as_str().map(norm).filter(|n| !n.is_empty()) else {
                continue;
            };
            out.insert(pn.clone(), slug.to_owned());
            for c in p["children"].as_array().into_iter().flatten() {
                let (Some(cs), Some(cn)) = (
                    c["slug"].as_str(),
                    c[l].as_str().map(norm).filter(|n| !n.is_empty()),
                ) else {
                    continue;
                };
                out.insert(format!("{cn}{pn}"), cs.to_owned());
                out.insert(format!("{pn}{cn}"), cs.to_owned());
                child_names.entry(cn).or_default().push(cs.to_owned());
            }
        }
    }
    for (name, mut slugs) in child_names {
        slugs.dedup();
        if let [only] = slugs.as_slice() {
            out.entry(name).or_insert_with(|| only.clone());
        }
    }
    out
}

/// Everything derived from the catalogue; rebuilt off to the side and swapped in atomically.
pub(crate) struct Snapshot {
    pub(crate) catalog: Catalog,
    /// see `category_phrases`
    pub(crate) category_phrases: HashMap<String, String>,
    pub(crate) related: Related,
    pub(crate) avatars: Lookup,
    pub(crate) authors: Lookup,
    pub(crate) tags: Lookup,
    pub(crate) booth_tags: Lookup,
    pub(crate) categories: Value,
    pub(crate) version: i64,
    pub(crate) loaded_at: chrono::DateTime<chrono::Utc>,
    pub(crate) build_secs: f64,
}

pub(crate) async fn catalog_version(pool: &PgPool) -> Result<i64> {
    Ok(sqlx::query_scalar("select version from catalog_meta")
        .fetch_one(pool)
        .await?)
}

/// A rebuild reloads every item (~25 s, twice the memory), so worker bumps during a busy backlog are
/// folded into at most one rebuild per gap. The admin "reload now" skips the wait.
const MIN_RELOAD_GAP: std::time::Duration = std::time::Duration::from_secs(300);

/// Rebuilds the snapshot when the worker bumps catalog_meta.version (checked every 30 s, rebuilt at most
/// once per `MIN_RELOAD_GAP`, or on demand).
/// The old snapshot keeps serving during the rebuild, so peak memory is roughly two catalogues.
pub(crate) async fn reloader(state: Arc<AppState>) {
    let mut last_build = Instant::now();
    loop {
        let forced = tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => false,
            _ = state.reload.notified() => true,
        };
        if !forced && last_build.elapsed() < MIN_RELOAD_GAP {
            continue;
        }
        let version = match catalog_version(&state.pool).await {
            Ok(v) => v,
            Err(e) => {
                eprintln!("reload check: {e:#}");
                continue;
            }
        };
        if version == state.snap().version {
            continue;
        }
        last_build = Instant::now();
        // an explicit admin reload rebuilds tag centroids instead of carrying stale ones over
        let prev_centroids = (!forced)
            .then(|| state.snap().related.centroids.clone())
            .flatten();
        match build_snapshot(&state.pool, version, prev_centroids, index_dir()).await {
            Ok(s) => {
                println!(
                    "catalogue reloaded: version {version}, {} docs",
                    s.catalog.len()
                );
                state.snap.store(Arc::new(s));
            }
            Err(e) => eprintln!(
                "catalogue reload failed, keeping version {}: {e:#}",
                state.snap().version
            ),
        }
    }
}

/// Where the text index is kept: `INDEX_DIR`, by default `textindex`; `INDEX_DIR=""` keeps it in RAM.
pub(crate) fn index_dir() -> Option<std::path::PathBuf> {
    let root = std::env::var("INDEX_DIR").unwrap_or_else(|_| "textindex".into());
    (!root.is_empty()).then(|| root.into())
}

/// The avatars as search reads them: the model names, keyed by slug, names and aliases, and the names related searches
/// leave out (related.rs).
async fn avatar_lookup(pool: &PgPool, catalog: &Catalog) -> Result<(Lookup, AvatarNames)> {
    let avatars = sqlx::query_as::<_, (String, String, Option<String>, Option<String>, Vec<String>, Option<String>)>(
        "select slug, name_en, name_ja, name_ko, aliases, coalesce((select b.images[1] from booth_images b where b.item_id = a.avatar_item_id), a.image_url) from avatars a",
    )
    .fetch_all(pool)
    .await?;
    let names = AvatarNames::new(
        avatars
            .iter()
            .flat_map(|(_, en, ja, ko, aliases, _)| {
                [Some(en), ja.as_ref(), ko.as_ref()]
                    .into_iter()
                    .flatten()
                    .chain(aliases)
            })
            .map(String::as_str),
    );
    let lookup = avatars
        .into_iter()
        .map(|(slug, en, ja, ko, aliases, image_url)| {
            let n = catalog.avatars.len(&slug);
            let keys = [Some(slug.clone()), Some(en.clone()), ja.clone(), ko.clone()]
                .into_iter()
                .flatten()
                .chain(aliases)
                .collect();
            (
                keys,
                json!({ "slug": slug, "en": en, "ja": ja, "ko": ko, "image_url": image_url }),
                n,
            )
        })
        .collect();
    Ok((Lookup::new(lookup), names))
}

/// Readies the recommender's per-item profile with what the catalogue build does not read. A BOOTH tag that names an
/// avatar (`マヌカ`, `桔梗対応`) repeats the avatar signal, and one spelt like a smart tag (`ドレス`) repeats that tag,
/// so the profile counts neither again; a smart tag that names an avatar (`hakka`) is left out the same way. The
/// top-level categories are marked, because every item of a subcategory carries its parent too.
fn refine_profile(
    catalog: &mut Catalog,
    avatars: &AvatarNames,
    smart_spellings: &HashSet<String>,
    parents: &HashSet<String>,
) {
    catalog.profile.drop_tags(
        |t| smart_spellings.contains(&t.to_lowercase()) || avatars.named_in(&fold(t)),
        |t| avatars.named_in(&fold(t)),
    );
    catalog
        .profile
        .mark_parent_cats(|slug| parents.contains(slug));
}

/// `centroids`: the previous snapshot's tag centroids, which carry over while they are recent (related.rs). `dir`:
/// the text index's directory (`index_dir`); text content selects the index there, so metadata-only reloads reuse it.
pub(crate) async fn build_snapshot(
    pool: &PgPool,
    version: i64,
    centroids: Option<Arc<TagCentroids>>,
    dir: Option<std::path::PathBuf>,
) -> Result<Snapshot> {
    let pool = pool.clone();
    let t0 = Instant::now();
    let docs = db::load_docs(&pool).await?;
    let tag_rows = db::load_tag_rows(&pool).await?;
    println!(
        "loaded {} docs and {} tag translations in {:.1}s",
        docs.len(),
        tag_rows.len(),
        t0.elapsed().as_secs_f64()
    );
    let t1 = Instant::now();
    let tag_words = TagWords::new(tag_rows.iter().map(TagRow::words));
    let mut catalog = tokio::task::spawn_blocking(move || {
        Catalog::build_with_tag_words(
            docs,
            &tag_words,
            chrono::Utc::now().timestamp(),
            dir.as_deref(),
        )
    })
    .await??;
    let labels = TagLabels::new(&tag_rows, catalog.tags());
    drop(tag_rows);
    println!(
        "built index in {:.1}s, bitmaps ~{} KB",
        t1.elapsed().as_secs_f64(),
        catalog.bitmap_bytes() / 1024
    );

    let (avatars, avatar_names) = avatar_lookup(&pool, &catalog).await?;
    let authors = sqlx::query_as::<_, (String, Option<String>)>("select distinct on (author_name) author_name, author_icon from items order by author_name, scraped_at desc")
        .fetch_all(&pool)
        .await?
        .into_iter()
        .map(|(name, icon)| (vec![name.clone()], json!({ "name": name, "image_url": icon }), catalog.authors.len(&name)))
        .collect();
    let smart_rows = sqlx::query_as::<_, (i32, String, String, Option<String>, Vec<String>)>(
        "select id, name, display, display_zh, aliases from smart_tags",
    )
    .fetch_all(&pool)
    .await?;
    let smart_spellings: HashSet<String> = smart_rows
        .iter()
        .flat_map(|(_, name, display, _, aliases)| db::smart_tag_spellings(name, display, aliases))
        .collect();
    let tags = smart_rows
        .into_iter()
        .map(|(id, name, display, display_zh, aliases)| {
            let n = catalog.smart_tags.len(&name);
            let keys = aliases.iter().cloned().chain([name.clone(), display.clone()]).chain(display_zh.clone()).collect();
            (keys, json!({ "name": name, "display": display, "display_zh": display_zh, "master_id": id, "aliases": aliases }), n)
        })
        .collect();
    let booth_tags = catalog
        .booth_tags
        .keys()
        .map(|t| {
            (
                vec![t.clone()],
                json!({ "name": t }),
                catalog.booth_tags.len(t),
            )
        })
        .collect();
    let categories: Value = sqlx::query_scalar(
        "select coalesce(jsonb_agg(jsonb_build_object('slug', p.slug, 'en', p.name_en, 'ja', p.name_ja, 'ko', p.name_ko, 'zh', p.name_zh, 'mode', p.mode,
            'children', (select coalesce(jsonb_agg(jsonb_build_object('slug', c.slug, 'en', c.name_en, 'ja', c.name_ja, 'ko', c.name_ko, 'zh', c.name_zh,
                'group_en', c.group_en, 'group_ja', c.group_ja, 'group_ko', c.group_ko, 'group_zh', c.group_zh) order by c.name_en), '[]')
                from smart_categories c where c.parent_slug = p.slug)) order by p.name_en), '[]')
         from smart_categories p where p.parent_slug is null",
    )
    .fetch_one(&pool)
    .await?;
    let parents: HashSet<String> = categories
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["slug"].as_str().map(str::to_owned))
        .collect();
    // matching every distinct BOOTH tag against the avatar names takes about 0.3 s on a full catalogue
    let (catalog, avatar_names) = tokio::task::spawn_blocking(move || {
        refine_profile(&mut catalog, &avatar_names, &smart_spellings, &parents);
        (catalog, avatar_names)
    })
    .await?;
    let t2 = Instant::now();
    let previous = centroids.clone();
    let centroids = TagCentroids::current(&pool, &catalog, centroids).await?;
    if let Some(c) = centroids
        .as_ref()
        .filter(|c| previous.is_none_or(|p| !Arc::ptr_eq(&p, c)))
    {
        println!(
            "built {} tag centroids in {:.1}s, ~{} KB",
            c.len(),
            t2.elapsed().as_secs_f64(),
            c.bytes() / 1024
        );
    }

    Ok(Snapshot {
        catalog,
        category_phrases: category_phrases(&categories),
        related: Related {
            avatars: avatar_names,
            centroids,
            labels,
        },
        avatars,
        authors: Lookup::new(authors),
        tags: Lookup::new(tags),
        booth_tags: Lookup::new(booth_tags),
        categories: json!({ "categories": categories }),
        version,
        loaded_at: chrono::Utc::now(),
        build_secs: t0.elapsed().as_secs_f64(),
    })
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn lookup_keeps_input_order_when_counts_tie() {
        let entries = [
            ("first", 10),
            ("second", 10),
            ("popular", 20),
            ("unused", 0),
        ]
        .into_iter()
        .map(|(slug, count)| (vec![slug.into()], json!({ "slug": slug }), count))
        .collect();
        let lookup = Lookup::new(entries);
        let slugs: Vec<_> = lookup
            .0
            .iter()
            .map(|(_, item, _)| item["slug"].as_str().unwrap())
            .collect();
        assert_eq!(slugs, ["popular", "first", "second"]);
    }

    #[test]
    fn model_names_are_split_out_of_the_query() {
        let entry = |slug: &str, names: &[&str]| {
            (
                names
                    .iter()
                    .map(|n| n.to_string())
                    .chain([slug.to_string()])
                    .collect(),
                json!({ "slug": slug }),
                10u64,
            )
        };
        let l = Lookup::new(vec![
            entry("shinano", &["Shinano", "しなの"]),
            entry("rusk", &["Rusk Dragon"]),
            entry("io", &["IO"]),
            entry("kokoa", &["ここあ"]),
            entry("lime", &["ＬＩＭＥ Ｄｏｌｌ"]),
        ]);
        let split = |q| {
            let (rest, names, _) = l.split_names(q, |_| false);
            (
                rest,
                names
                    .into_iter()
                    .map(|(slug, _)| slug)
                    .collect::<Vec<String>>(),
            )
        };
        assert_eq!(
            split("Shinano short hair"),
            ("short hair".into(), vec!["shinano".into()])
        );
        assert_eq!(
            split("しなの ボブ"),
            ("ボブ".into(), vec!["shinano".into()])
        );
        assert_eq!(
            split("rusk dragon wings"),
            ("wings".into(), vec!["rusk".into()])
        );
        // width and case do not matter; kana are kept as written, so the word ココア is not the model ここあ
        assert_eq!(split("ココア ドレス"), ("ココア ドレス".into(), vec![]));
        assert_eq!(
            split("ＳＨＩＮＡＮＯ bob"),
            ("bob".into(), vec!["shinano".into()])
        );
        assert_eq!(
            split("lime doll coat"),
            ("coat".into(), vec!["lime".into()])
        );
        // the pickers filter the same way: "ＳＨＩ" finds Shinano
        let found = l.find("ＳＨＩ", 0, 20);
        assert_eq!(found["items"][0]["slug"], "shinano");
        // too short to be taken as a name
        assert_eq!(split("io hair"), ("io hair".into(), vec![]));
        assert_eq!(split("short hair"), ("short hair".into(), vec![]));
        // a name repeated in a row is one
        assert_eq!(
            split("shinano Shinano bob"),
            ("bob".into(), vec!["shinano".into()])
        );

        // each name with the words it was read from, as typed; a repeated one with the first one's
        let words = |q| l.split_names(q, |_| false).1;
        assert_eq!(
            words("Shinano short hair"),
            vec![("shinano".into(), vec!["Shinano"])]
        );
        assert_eq!(
            words("しなの ボブ"),
            vec![("shinano".into(), vec!["しなの"])]
        );
        assert_eq!(
            words("Rusk Dragon wings"),
            vec![("rusk".into(), vec!["Rusk", "Dragon"])]
        );
        assert_eq!(
            words("shinano Shinano bob"),
            vec![("shinano".into(), vec!["shinano"])]
        );
    }

    #[test]
    fn a_name_two_models_share_names_neither() {
        let entry = |slug: &str, name: &str| {
            (
                vec![name.to_string(), slug.to_string()],
                json!({ "slug": slug }),
                10u64,
            )
        };
        // the other one has no item yet, so it is no model name
        let unused = (
            vec!["Mio".to_string(), "mio-alca".to_string()],
            json!({ "slug": "mio-alca" }),
            0u64,
        );
        let one = Lookup::new(vec![entry("mio-minato", "Mio"), unused]);
        assert_eq!(
            one.split_names("mio dress", |_| false).1,
            vec![("mio-minato".to_string(), vec!["mio"])]
        );
        let two = Lookup::new(vec![entry("mio-minato", "Mio"), entry("mio-alca", "Mio")]);
        assert_eq!(
            two.split_names("mio dress", |_| false),
            ("mio dress".to_string(), vec![], vec![])
        );
        // each still answers to its own slug
        assert_eq!(
            two.split_names("mio-alca dress", |_| false).1,
            vec![("mio-alca".to_string(), vec!["mio-alca"])]
        );
        // a word one typo from a name reads as that model, but from a name two models share as neither
        let alone = Lookup::new(vec![entry("shirona-a", "Shirona")]);
        assert_eq!(alone.split_names("shiron coat", |_| false).2, ["shiron"]);
        let shared = Lookup::new(vec![
            entry("shirona-a", "Shirona"),
            entry("shirona-b", "Shirona"),
        ]);
        assert_eq!(
            shared.split_names("shiron coat", |_| false),
            ("shiron coat".to_string(), vec![], vec![])
        );
    }

    #[sqlx::test(migrations = "../core/migrations")]
    #[ignore = "requires PostgreSQL with pgvector"]
    async fn model_names_include_the_aliases(pool: PgPool) {
        // kumaly is ひきくまりのクマリ / Kumaly; a model is a name once it has items
        sqlx::raw_sql(
            "update avatars set aliases = '{クマリ}' where slug = 'kumaly';
             insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at) values (1, 'ドレス', 's', 'u', false, 'ok', now());
             insert into item_avatars (item_id, avatar_slug) values (1, 'kumaly');",
        )
        .execute(&pool)
        .await
        .unwrap();
        let catalog = Catalog::build(db::load_docs(&pool).await.unwrap(), 0, None).unwrap();
        let (models, names) = avatar_lookup(&pool, &catalog).await.unwrap();
        assert_eq!(
            models.split_names("クマリ ドレス", |_| false).1,
            vec![("kumaly".to_string(), vec!["クマリ"])]
        );
        assert_eq!(
            models.split_names("Kumaly", |_| false).1,
            vec![("kumaly".to_string(), vec!["Kumaly"])]
        );
        // related searches leave out a tag that is an alias
        assert!(names.named_in(&fold("クマリ")));
    }

    #[sqlx::test(migrations = "../core/migrations")]
    #[ignore = "requires PostgreSQL with pgvector"]
    async fn the_recommender_profile_drops_restated_tags_and_marks_parent_categories(pool: PgPool) {
        // クマリ names an avatar, 衣装 spells the smart tag clothing, ハッカ the smart tag hakka, which names an avatar
        sqlx::raw_sql(
            "update avatars set aliases = '{クマリ}' where slug = 'kumaly';
             insert into items (id, title, author_name, author_uri, is_adult, status, scraped_at, booth_tags)
                 values (1, 'コート', 's', 'u', false, 'ok', now(), '{クマリ,衣装,ハッカ,ニット}');
             insert into item_categories (item_id, category_slug, is_primary) values (1, 'clothing--coats-and-jackets', true);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let snap = build_snapshot(&pool, 1, None, None).await.unwrap();
        let (catalog, doc) = (&snap.catalog, snap.catalog.doc(1).unwrap());
        let p = &catalog.profile;
        assert_eq!(
            p.booth_tags_of(doc)
                .iter()
                .map(|&t| p.booth_tag_name(t))
                .collect::<Vec<_>>(),
            ["ニット"]
        );
        assert_eq!(
            p.smart_tags_of(doc)
                .iter()
                .map(|&t| p.smart_tag_name(t))
                .collect::<Vec<_>>(),
            ["clothing"]
        );
        let cats: Vec<(&str, bool)> = p
            .cats_of(doc)
            .iter()
            .map(|&c| (p.cat_name(c), p.is_parent_cat(c)))
            .collect();
        assert_eq!(
            cats,
            [("clothing", true), ("clothing--coats-and-jackets", false)]
        );
        // search still reads every tag
        assert_eq!(catalog.booth_tags.len("クマリ"), 1);
    }

    #[test]
    fn a_misspelt_model_name_is_read_as_the_model() {
        let entry = |slug: &str, names: &[&str]| {
            (
                names
                    .iter()
                    .map(|n| n.to_string())
                    .chain([slug.to_string()])
                    .collect(),
                json!({ "slug": slug }),
                10u64,
            )
        };
        let l = Lookup::new(vec![
            entry("shinano", &["Shinano"]),
            entry("manuka", &["Manuka"]),
            entry("karin", &["Karin"]),
            entry("karen", &["Karen"]),
            entry("lime", &["Lime"]),
        ]);
        let split = |q, known: &[&str]| {
            let (rest, names, typo) = l.split_names(q, |w| known.contains(&w));
            (rest, names, typo)
        };
        // a letter added, swapped, changed; the words as typed
        assert_eq!(
            split("shinnano short hair", &[]),
            (
                "short hair".into(),
                vec![("shinano".into(), vec!["shinnano"])],
                vec!["shinnano"]
            )
        );
        assert_eq!(
            split("Mnauka dress", &[]),
            (
                "dress".into(),
                vec![("manuka".into(), vec!["Mnauka"])],
                vec!["Mnauka"]
            )
        );
        assert_eq!(split("shinaxo", &[]).2, ["shinaxo"]);
        // a name spelt right is no typo; only the misspelt one of two names is
        assert!(split("shinano bob", &[]).2.is_empty());
        assert_eq!(split("shinano mnauka", &[]).2, ["mnauka"]);
        // a word the catalogue has is that word, not a model one typo away
        assert_eq!(
            split("shinnano bob", &["shinnano"]),
            ("shinnano bob".into(), vec![], vec![])
        );
        // two models one typo away: neither; under 5 letters or two typos: not a name
        assert_eq!(split("karon", &[]), ("karon".into(), vec![], vec![]));
        assert_eq!(split("lume", &[]), ("lume".into(), vec![], vec![]));
        assert_eq!(
            split("shinnanoo", &[]),
            ("shinnanoo".into(), vec![], vec![])
        );
        // a misspelling after the right name is dropped with its repeat, so no typo was read
        assert_eq!(
            split("shinano shinnano bob", &[]),
            (
                "bob".into(),
                vec![("shinano".into(), vec!["shinano"])],
                vec![]
            )
        );
        assert_eq!(split("shinnano shinano bob", &[]).2, ["shinnano"]);
    }

    /// Fixed samples of what a typo reading turns into, so a change to it shows up here (owner, 2026-11-15). The
    /// site offers the words as typed (`typo=false`) when a model was read from a typo.
    #[test]
    fn typo_reading_samples() {
        let entry = |slug: &str, name: &str| {
            (
                vec![name.to_string(), slug.to_string()],
                json!({ "slug": slug }),
                10u64,
            )
        };
        let l = Lookup::new(vec![
            entry("chiffon", "Chiffon"),
            entry("shinano", "Shinano"),
            entry("karin", "Karin"),
            entry("karen", "Karen"),
        ]);
        let split = |q, known: &[&str]| {
            let (rest, names, typo) = l.split_names(q, |w| known.contains(&w));
            (
                rest,
                names
                    .into_iter()
                    .map(|(slug, words)| (slug, words.join(" ")))
                    .collect::<Vec<_>>(),
                typo,
            )
        };
        let model = |slug: &str, words: &str| vec![(slug.to_string(), words.to_string())];
        // an ordinary misspelt word becomes a model filter: "chifon" is in no title, so it reads as Chiffon
        assert_eq!(
            split("chifon dress", &["dress"]),
            ("dress".into(), model("chiffon", "chifon"), vec!["chifon"])
        );
        assert_eq!(
            split("shinnano", &[]),
            (
                String::new(),
                model("shinano", "shinnano"),
                vec!["shinnano"]
            )
        );
        assert_eq!(
            split("Chiffon dress", &["dress"]),
            ("dress".into(), model("chiffon", "Chiffon"), vec![])
        );
        // a word the catalogue has is that word, not the model one typo away
        assert_eq!(
            split("chifon dress", &["chifon", "dress"]),
            ("chifon dress".into(), vec![], vec![])
        );
        // one typo from both Karin and Karen
        assert_eq!(
            split("karan skirt", &[]),
            ("karan skirt".into(), vec![], vec![])
        );
    }
}
