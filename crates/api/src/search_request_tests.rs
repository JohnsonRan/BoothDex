use super::*;

#[test]
fn a_booth_item_link_or_a_long_number_is_an_item_reference() {
    use ItemReference::{Link, Number};
    for (q, expected) in [
        ("https://booth.pm/ja/items/8962830", Link(8962830)),
        ("http://booth.pm/zh-cn/items/8962830/", Link(8962830)),
        ("booth.pm/ko/items/8962830", Link(8962830)),
        (
            "https://www.booth.pm/en/items/8962830?srsltid=abc#gallery",
            Link(8962830),
        ),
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
