use super::{DocProfile, Index};

#[test]
fn csr_and_doc_profile_resolve_deterministic_ids_and_empty_docs() {
    let mut authors = Index::default();
    authors.add("ShopB", 0);
    authors.add("ShopA", 1);
    authors.add("ShopB", 2);

    let mut avatars = Index::default();
    avatars.add("shinano", 0);
    avatars.add("manuka", 0);
    avatars.add("shinano", 2);

    let mut cats = Index::default();
    cats.add("hair", 0);
    cats.add("clothing", 2);

    let mut smart_tags = Index::default();
    smart_tags.add("bob", 0);
    smart_tags.add("dress", 2);

    let mut booth_tags = Index::default();
    booth_tags.add("ショート", 0);

    let profile = DocProfile::build(&authors, &avatars, &cats, &smart_tags, &booth_tags, 3);

    // Deterministic alphabetical order: ShopA -> 0, ShopB -> 1
    assert_eq!(profile.shop_name(profile.shop_of(0)), "ShopB");
    assert_eq!(profile.shop_name(profile.shop_of(1)), "ShopA");
    assert_eq!(profile.shop_name(profile.shop_of(2)), "ShopB");
    assert_eq!(profile.shop_of(1), 0);
    assert_eq!(profile.shop_of(0), 1);

    // Multi-value doc 0 gets sorted avatar IDs ("manuka", "shinano")
    let a0: Vec<&str> = profile
        .avatars_of(0)
        .iter()
        .map(|&id| profile.avatar_name(id))
        .collect();
    assert_eq!(a0, ["manuka", "shinano"]);

    // Empty doc 1 has no avatars, categories, or smart tags
    assert!(profile.avatars_of(1).is_empty());
    assert!(profile.cats_of(1).is_empty());
    assert!(profile.smart_tags_of(1).is_empty());

    // Doc 2 lookup
    assert_eq!(
        profile
            .cats_of(2)
            .iter()
            .map(|&id| profile.cat_name(id))
            .collect::<Vec<_>>(),
        ["clothing"]
    );
    assert_eq!(
        profile
            .smart_tags_of(2)
            .iter()
            .map(|&id| profile.smart_tag_name(id))
            .collect::<Vec<_>>(),
        ["dress"]
    );
}

#[test]
fn dropped_tags_leave_the_profile_and_parent_categories_are_marked() {
    let mut booth_tags = Index::default();
    booth_tags.add("マヌカ", 0);
    booth_tags.add("ニット", 0);
    booth_tags.add("マヌカ", 1);
    let mut smart_tags = Index::default();
    smart_tags.add("hakka", 0);
    smart_tags.add("dress", 0);
    let mut cats = Index::default();
    cats.add("clothing", 0);
    cats.add("clothing--outfit-dresses", 0);

    let mut profile = DocProfile::build(
        &Index::default(),
        &Index::default(),
        &cats,
        &smart_tags,
        &booth_tags,
        2,
    );
    profile.drop_tags(|t| t == "マヌカ", |t| t == "hakka");
    profile.mark_parent_cats(|c| c == "clothing");

    let booth = |d| {
        profile
            .booth_tags_of(d)
            .iter()
            .map(|&t| profile.booth_tag_name(t))
            .collect::<Vec<_>>()
    };
    assert_eq!(booth(0), ["ニット"]);
    assert!(booth(1).is_empty());
    assert_eq!(
        profile
            .smart_tags_of(0)
            .iter()
            .map(|&t| profile.smart_tag_name(t))
            .collect::<Vec<_>>(),
        ["dress"]
    );
    let cats: Vec<(&str, bool)> = profile
        .cats_of(0)
        .iter()
        .map(|&c| (profile.cat_name(c), profile.is_parent_cat(c)))
        .collect();
    assert_eq!(
        cats,
        [("clothing", true), ("clothing--outfit-dresses", false)]
    );
}
