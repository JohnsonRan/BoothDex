use super::candidates::{Seed, UserProfile};
use super::score::rank;
use super::tests::doc;
use crate::catalog::{Catalog, DocInput};
use crate::search_request::Adult;

const PROPS: &str = "world--downloadable-prop";
const SECONDARY: &str = "world--downloadable-texture";
const OTHER: &str = "world--downloadable-shader";

fn item(id: i64, avatar: &str, leaves: &[&str], tags: &[&str], likes: i32) -> DocInput {
    let mut d = doc(id, &format!("shop-{id}"));
    d.avatars = vec![avatar.into()];
    d.categories = leaves
        .iter()
        .map(|&l| (l.to_owned(), true))
        .chain([("world".to_owned(), true)])
        .collect();
    d.booth_tags = tags.iter().map(|&t| t.into()).collect();
    d.likes = likes;
    d
}

/// About a fifth of the top goes to subcategories the history does not know, for the history's avatar, even when
/// known items outscore them all.
#[test]
fn for_you_explores_subcategories_outside_the_history() {
    let now = 1_700_000_000i64;
    // a Manuka props history (1-3); seed 3 is also filed under a secondary subcategory, as item 900 is
    let mut docs = vec![
        item(1, "manuka", &[PROPS], &["prop-style"], 10),
        item(2, "manuka", &[PROPS], &["prop-style"], 10),
        item(3, "manuka", &[PROPS, SECONDARY], &["prop-style"], 10),
        item(900, "manuka", &[SECONDARY], &[], 10),
    ];
    // more known items than one scan reaches, all scoring above any item outside the history's subcategories
    docs.extend((1_000..1_450).map(|id| item(id, "manuka", &[PROPS], &["prop-style"], 10)));
    // a subcategory the history never saw: enough items to keep its tag under the broad-tag share; none carries it
    docs.extend((10_000..13_000).map(|id| item(id, "manuka", &[OTHER], &[], 1)));
    // items of that subcategory for another avatar, trending above all of the history's
    docs.extend((20_000..20_200).map(|id| item(id, "karin", &[OTHER], &[], 100)));
    let mut catalog = Catalog::build(docs, now, None).unwrap();
    catalog.profile.mark_parent_cats(|c| !c.contains("--"));
    let seeds: Vec<Seed> = [1, 2, 3]
        .map(|id| Seed {
            doc: catalog.doc(id).unwrap(),
            item_id: id,
            weight: 1.0,
        })
        .into();

    // one seed's secondary subcategory does not make the whole subcategory familiar
    let profile = UserProfile::build(&catalog, &seeds, &[]);
    assert!(
        profile.explores(&catalog, catalog.doc(900).unwrap())
            && !profile.explores(&catalog, catalog.doc(1_000).unwrap())
    );

    let allowed = catalog.allowed_adult(Adult::Safe, false) - catalog.docs_for(&[1, 2, 3]);
    let rec = rank(&catalog, &seeds, &[], &[], &[], &allowed, now);
    let mut ordered: Vec<u32> = rec.docs.iter().collect();
    ordered.sort_unstable_by(|a, b| rec.scores[b].total_cmp(&rec.scores[a]));
    let top = |n: usize, ids: std::ops::Range<i64>| {
        ordered[..n]
            .iter()
            .filter(|&&d| ids.contains(&catalog.ids[d as usize]))
            .count()
    };
    assert!(
        (3..=8).contains(&top(30, 10_000..13_000)),
        "top 30 explores {}",
        top(30, 10_000..13_000)
    );
    assert!(
        (15..=24).contains(&top(100, 10_000..13_000)),
        "top 100 explores {}",
        top(100, 10_000..13_000)
    );
    assert_eq!(
        top(100, 20_000..20_200),
        0,
        "another avatar's items in the top 100"
    );
}
