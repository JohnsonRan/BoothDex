use super::*;

fn request(query: &str) -> SearchRequest {
    SearchRequest::from(&Params::parse(query))
}

#[test]
fn a_query_with_no_sort_sorts_by_relevance() {
    assert!(matches!(request("q=dress").sort, Sort::Relevant));
    assert!(matches!(request("sort=relevant").sort, Sort::Relevant));
    assert!(matches!(request("v=for-you").view, View::ForYou));
    assert!(matches!(request("v=for-you").sort, Sort::Relevant));
    assert!(matches!(request("v=for-you&sort=recommended").sort, Sort::Relevant));
    assert!(matches!(request("q=dress&sort=newest").sort, Sort::Newest));
    assert!(matches!(request("q=dress&sort=nonsense").sort, Sort::Trending));
}

#[test]
fn a_booth_item_link_or_a_long_number_is_an_item_reference() {
    use ItemReference::{Link, Number};
    for (q, expected) in [
        ("https://booth.pm/ja/items/8962830", Link(8962830)),
        ("http://booth.pm/zh-cn/items/8962830/", Link(8962830)),
        ("booth.pm/ko/items/8962830", Link(8962830)),
        ("https://www.booth.pm/en/items/8962830?srsltid=abc#gallery", Link(8962830)),
        ("https://shop-name.booth.pm/items/7164608", Link(7164608)),
        ("  HTTPS://Shop.BOOTH.pm/items/123/#top ", Link(123)),
        ("8962830", Number(8962830)),
        ("１２３４５", Number(12345)),
    ] {
        assert_eq!(item_reference(q), Some(expected), "{q}");
    }
    for q in [
        "2024",
        "1000",
        "skirt 8962830",
        "8962830 skirt",
        "https://booth.pm/ja/items/8962830 skirt",
        "https://booth.pm/ja/browse/8962830",
        "https://booth.pm/items/8962830",
        "https://booth.pm//items/8962830",
        "https://booth.pm/ja/items/8962830/images",
        "https://booth.pm/ja/items/89x62830",
        "https://booth.pm/ja/items/+123",
        "https://booth.pm/ja/items/-1",
        "https://shop.booth.pm/items/+8962830",
        "https://a.b.booth.pm/items/8962830",
        "https://booth.pm.example.com/ja/items/8962830",
        "https://example.com/ja/items/8962830",
        "https://example.com/?.booth.pm/items/8962830",
        "ftp://booth.pm/ja/items/8962830",
        "99999999999999999999",
    ] {
        assert_eq!(item_reference(q), None, "{q}");
    }
}

#[test]
fn without_reads_groups_in_order_and_only_filter_names() {
    assert_eq!(without_groups("sc=a&without=sc+pmin,pmax+if"), [vec!["sc"], vec!["pmin", "pmax"], vec!["if"]]);
    // the web proxy re-encodes the separators
    assert_eq!(without_groups("without=sc%2Bpmin%2Cpmax"), [vec!["sc"], vec!["pmin", "pmax"]]);
    assert_eq!(without_groups("without=q,sc+page+nonsense"), [vec!["sc"], vec![], vec![]]);
    assert_eq!(without_groups(&format!("without={}", ["sc"; 12].join("+"))).len(), MAX_WITHOUT);
    assert!(without_groups("q=sc").is_empty());
    assert_eq!(query_without("q=a&pmin=5&sc=x&pmax=9", &["pmin", "pmax"]), "q=a&sc=x");
}
