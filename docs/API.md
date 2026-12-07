# API reference

The public HTTP API of `api`, version 1, reached through `web` under `/api/v1`. The full specification, with every parameter, schema and error code, is [openapi.yaml](openapi.yaml) (OpenAPI 3.2), which the API also serves at `GET /api/v1/openapi.yaml`. What a search does with its words is in [Search behaviour](SEARCH.md).

## Conventions

- Paths are under `/api/v1`, on the site's own origin. JSON names are `snake_case`.
- A list parameter repeats its name: `avatar=shinano&avatar=kipfel`. It keeps its first 10 values; `avatar` keeps 50 and `id` 100. A parameter that takes one value reads its first one, and a value outside its schema, an empty one included, reads as its default.
- Paged lists take `page`, from 1, and `per_page`.
- Every error is `application/problem+json` ([RFC 9457](https://www.rfc-editor.org/rfc/rfc9457)) with a stable `code`.
- A request over a rate limit is refused with `429` and `Retry-After`. When a Turnstile check lifts the limit, the problem's `code` is `verification_offered` and `site_key` holds the key for `POST /auth/verification`.
- Account endpoints read the `session` cookie that `POST /auth/login` or `POST /auth/passkey/login` sets. A browser write that is not same-origin is refused with `cross_site_request`.
- While the catalogue loads after a start, every operation answers `503` with `Retry-After` and the code `starting`.
- Readiness is outside version 1: `GET /api/health` answers 200 once the catalogue is loaded and 503 while it loads.

## Endpoints

| Method and path | Does |
|---|---|
| `GET /items` | Search items: one page of card records |
| `GET /items/facets` | Count the items of a search by facet |
| `GET /items/batch?id=` | Full records of several items |
| `GET /items/{id}` | Full record of one item |
| `GET /items/{id}/images` | An item's gallery |
| `GET /items/feed` | A search as an RSS feed |
| `GET /avatars`, `/shops`, `/tags`, `/booth-tags` | Lookups, with `q`, `page` and `per_page` |
| `GET /categories` | Smart categories |
| `GET /search/suggestions?q=` | Items and filters that match a text |
| `GET /search/related` | Related searches; see [Related searches](#related-searches) |
| `GET /auth/registration` | Whether registration is open, Turnstile site key, and whether passkeys are available |
| `POST /auth/register`, `/auth/login`, `/auth/logout` | Create an account, sign in with password, sign out |
| `POST /auth/passkey/options`, `/auth/passkey/login` | Start and finish discoverable passkey sign-in |
| `POST /auth/verification` | Pass a Turnstile check for higher anonymous rate limits |
| `GET`, `PATCH`, `DELETE /me` | The signed-in account: read it, change the display name, delete it |
| `PUT /me/password` | Change the password |
| `GET /me/passkeys`, `POST /me/passkeys/options`, `POST /me/passkeys` | List passkeys and register a new passkey |
| `PATCH`, `DELETE /me/passkeys/{id}` | Rename or delete a passkey |
| `GET /me/reauth`, `POST /me/reauth/options`, `POST /me/reauth`, `POST /me/reauth/password` | Read step-up status and re-authenticate with a passkey or password |
| `GET`, `PATCH /me/preferences` | Stored site settings |
| `GET`, `PUT /me/avatars` | The avatars the account owns |
| `GET /me/favorites`, `/me/favorites/facets` | Search and count the favourite items |
| `GET /me/favorites/ids`, `PUT`, `DELETE /me/favorites/{id}` | The favourites' ids; add or remove one |
| `GET /me/recommendations`, `/me/recommendations/facets` | Search and count the recommended items |
| `GET`, `POST`, `DELETE /me/views` | The recently viewed items |
| `GET`, `POST /me/saved-searches`, `PATCH`, `DELETE /me/saved-searches/{id}` | Saved searches |
| `GET /me/sessions`, `DELETE /me/sessions/{id}` | Signed-in sessions |
| `GET`, `POST /guestbook/entries` | Guestbook messages |
| `GET /openapi.yaml` | This specification, as YAML |

## Search parameters

`GET /items`, `/me/favorites`, `/me/recommendations`, their `facets` and `GET /items/feed` take these filters.

| Parameter | Effect |
|---|---|
| `q` | Text to search for; avatar and category names in it act as filters. A BOOTH item link, or an item number of five or more digits, ranks that item first |
| `avatar` | Items that support any of these avatars |
| `shop` | Items from any of these shops, by shop name |
| `tag`, `exclude_tag` | Items with every one of these BoothDex tags; without any of these |
| `booth_tag`, `exclude_booth_tag` | Items with every one of these BOOTH tags; without any of these |
| `category`, `primary_category` | Items in any of these smart categories; `primary_category=true` matches each item's primary category only |
| `booth_category` | Items in any of these BOOTH categories, by English name |
| `feature` | Items with every one of these features |
| `gender` | Items made for this body type |
| `content_rating` | `safe` (the default: SFW and Suggestive), `suggestive`, `nsfw` or `all` |
| `free`, `price_min`, `price_max` | Free items only; price bounds in yen, where a `price_max` of 15000 or more is no bound |
| `published_within`, `published_after`, `published_before` | Items published in the last `7d`, `30d`, `90d` or `1y`, or between two dates (UTC) |
| `kind`, `avatar_support` | `kind=avatar` keeps avatar bodies; `avatar_support` then keeps those items support, those none do, or `all` |

The searches and their facets, but not the feed, also take these:

| Parameter | Effect |
|---|---|
| `sort`, `order` (searches only) | `relevance`, `recommended`, `trending` (likes decayed by age), `newest`, `price`, `likes` or `title`; `asc` or `desc`. Without a `sort`, `/me/favorites` orders newest favourite first, `/me/recommendations` recommended first, and `/items` by relevance. Without a text query, `relevance` orders by trending, and recommended first on `/me/recommendations` |
| `semantic=false` | Leaves out the matches by meaning, so no embedding is asked for; the words, and the BOOTH tags that translate them, still match |
| `expand=false` | Leaves out the BOOTH tags that translate the query (`expanded_with`); the words still match the tag dictionary's words |
| `typo=false` | Reads no word as a misspelt avatar; a name spelt right still counts |
| `head` (searches only) | Returns records for the first `head` items of the page only; the paging fields stay those of the whole page |
| `without` (facets only) | A group of filter names, repeated for each group, at most 9. A search that finds nothing then also returns `wider_counts`: what it finds without each group, in order. A group naming `kind` counts the route's own view in place of the avatar bodies |

## Search response fields

An `ItemPage` reports how the search read its query.

| Field | Meaning |
|---|---|
| `semantic` | `used`: matches by meaning were merged with the word matches. `off`: no embeddings model is configured, or the search has no text query. `skipped`: no embedding was needed (`semantic=false`, a query that only names avatars, or an item link or number). `pending`: the AI provider was still embedding the query after the search's 2.5 s wait; the same search a moment later uses the result. `unavailable`: the provider failed, an embedding rate limit refused the request, or every provider slot stayed busy, and the search answered by words alone |
| `recognized` | What the search read the query's words as |
| `typo_tolerant` | The query's words matched nothing as typed and the typo retry found the results, or a misspelt word was read as an avatar |
| `name_typo` | A misspelt word was read as an avatar; that avatar's `recognized` entry has `typo` true |
| `expanded_with` | The BOOTH tags that translate the query and were searched too, when items only they found are among the results |
| `recommendation` | Recommendations only: `hybrid` (item vectors fused with profile signals), `signals` (profile signals alone) or `empty` (no favourites or browsing history, and no owned avatar with eligible items under the requested content rating) |
| `recommendation_version` | Recommendations only, when not empty: advances when the candidate pool is rebuilt, so a client paging through it starts again |

`GET /search/suggestions` searches the translating tags too. `GET /items/feed` leaves them out and does not match by meaning, so a feed's items do not move with them; its words still match the tag dictionary's words.

## Related searches

`GET /search/related` takes the search parameters and returns up to four related searches in `searches`. Each has a `label` and the `q` that searches it, with the query's avatar names kept.

They are BOOTH tags whose items' mean embedding is nearest to the query's. These tags are left out:

- tags that respell or translate the query, as the tag dictionary or the expansion reads it;
- tags that repeat one of the query's words, or that the tag dictionary translates as one (ロング, which reads "long", for "long hair");
- with `lang`, tags whose label respells the value in that language of another tag, on enough items to be offered itself, that the tag dictionary translates as the query or one of its words: one-piece reads 连衣裙 in Chinese, as ドレス does, which reads "dress", so "dress" does not offer it in Chinese but offers it as ワンピース in Japanese;
- tags that make the same search as a nearer one: their labels respell each other, or one tag respells the other or one of its dictionary values (wavy hair after ウェーブヘア, which reads "wavy hair");
- tags that name an avatar;
- tags that come from a few shops or from more than 5% of the items;
- tags that seldom go with the query's own matches;
- tags that find nothing under the same filters and content rating.

With `lang` (`en`, `ja`, `ko` or `zh`), `label` is the tag in that language when the tag dictionary has it. `q` uses that label when it has two or more letters or digits and its words find items, and the tag otherwise: one character, such as 长 for ロング, matches only where text segmentation leaves it a word of its own.

The endpoint reads only the embedding a search already stored for the query and never asks the AI provider. It returns none for a query without a stored embedding, for an item link or number, and while the configured embeddings model is not the one the items were embedded with.
