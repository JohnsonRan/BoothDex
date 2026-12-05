// Generated from the Rust response types (crates/api/src/api_types.rs). Do not edit:
// change the Rust types, then run `UPDATE_API_TYPES=1 cargo test -p api api_types`.

export type ItemResponse = { id: number, title: string, bio: string, author_name: string, author_uri: string, author_icon: string | null, booth_category: string | null, price_jpy: number | null, smart_price: number | null, likes: number, is_adult: boolean, content_rating: ContentRating | null, quest: string | null, features: Array<string>, status: Status, published_at: string | null, scraped_at: string, original_language: string | null, avatar_slug: string | null, supported: boolean, gender: Gender | null, needs_enrichment: boolean, last_listed_at: string | null, enrich_failures: number, media: Array<string>, booth_tags: Array<string>, variations: Array<Variation>, 
/**
 * AI translations by language, plus `original_language`. Kept as raw JSON: a few rows carry stray keys, and
 * the API passes them through untouched. The site sees the documented shape.
 */
translations: Translations, linked_avatars: Array<LinkedAvatar>, categories: Array<ItemCategory>, booth_images: Array<string> | null, booth_images_complete: boolean | null, 
/**
 * delisted, but re-uploaded by the shop under this id
 */
relisted_as: number | null, };

export type ContentRating = "SFW" | "Suggestive" | "NSFW";

export type Status = "ok" | "delisted";

export type Gender = "female" | "male";

export type Variation = { id: VariationId, name: string, price_jpy: number | null, status: string, type: string, };

export type VariationId = number | string;

export type LinkedAvatar = { slug: string, en: string, ja: string | null, ko: string | null, image_url: string | null, };

export type ItemCategory = { slug: string, is_primary: boolean, };

export type Translations = { zh?: Translation, en?: Translation, ja?: Translation, ko?: Translation, original_language?: string, };

export type Translation = { title?: string, bio?: string, 
/**
 * variation name -> translated name (null when the model returned none)
 */
variations?: { [key in string]: string | null }, };

export type SearchResponse = { count: number, page: number, totalPages: number, pageSize: number, sort: string, dir: string, boothCounts: { [key in string]: number }, smartCounts: { [key in string]: number }, featureCounts: { [key in string]: number }, items: Array<ItemResponse>, semantic: SemanticStatus, 
/**
 * what the search read the query's words as: the site marks those tokens
 */
recognized: Array<Recognized>, trace: Array<TraceStep>, timing: Timing, 
/**
 * for a search that finds nothing, asked with `without=`: what it finds without each group, in order
 */
widerCounts: Array<number>, 
/**
 * the query's words matched nothing as typed, so its word matches allow one typo per long word; or a word was
 * read as the model whose name it misspells
 */
typoTolerant: boolean, 
/**
 * a word was read as the model whose name it misspells; `typo=0` asks for the words as typed
 */
nameTypo: boolean, 
/**
 * BOOTH tags that translate the query, searched too, when items only they found are among the results;
 * `xl=0` asks for the words alone
 */
expandedWith: Array<string>, recommendation: RecommendationStatus, recommendationVersion?: number, };

export type SemanticStatus = "used" | "off" | "unavailable" | "pending" | "skipped";

export type RecommendationStatus = "off" | "hybrid" | "signals" | "empty";

export type Recognized = { kind: RecognizedKind, slug: string, 
/**
 * as typed
 */
words: Array<string>, 
/**
 * the words misspell the model's name, which no item has as a word
 */
typo: boolean, };

export type RecognizedKind = "model" | "category";

export type TraceStep = { step: string, ms: number, };

export type Timing = { searchMs: number, totalMs: number, };

export type RelatedResponse = { 
/**
 * best first; empty when there is nothing to offer
 */
searches: Array<RelatedSearch>, };

export type RelatedSearch = { 
/**
 * the tag as most items spell it
 */
label: string, 
/**
 * the query that searches it: the model names of the asked query, then the tag
 */
q: string, };

export type GuestbookPage = { 
/**
 * newest first
 */
entries: Array<GuestbookEntry>, 
/**
 * older messages follow; ask again with `before` set to the last id
 */
more: boolean, 
/**
 * the widget's site key; null while the guestbook is closed (either Turnstile key unset)
 */
site_key: string | null, };

export type GuestbookEntry = { id: number, nickname: string, body: string, status: GuestbookStatus, created_at: string, };

export type GuestbookStatus = "open" | "completed" | "not_planned";

export type Refusal = "sign_in_required" | "admins_only" | "cross_site_request" | "bad_credentials" | "too_many_attempts" | "account_disabled" | "registration_closed" | "display_name_required" | "bad_username" | "bad_email" | "password_too_short" | "name_taken" | "password_unchanged" | "wrong_current_password" | "wrong_password" | "admin_cannot_delete" | "bad_preferences" | "unknown_item" | "unknown_avatar" | "bad_request" | "bad_saved_search" | "saved_search_limit" | "unknown_saved_search" | "no_such_user" | "admin_cannot_be_disabled" | "no_such_job" | "bad_job" | "job_already_active" | "job_not_active" | "no_such_schedule" | "bad_schedule" | "bad_ai_settings" | "ai_key_required" | "ai_base_url_locked" | "ai_not_configured" | "provider_failed" | "verification_unavailable" | "verification_failed" | "verification_offered" | "verification_required" | "bad_turnstile_settings" | "bad_guestbook_entry" | "no_such_entry";

export type ItemPage = { items: Array<ItemResponse>, total: number, page: number, per_page: number, total_pages: number, sort: string, order: string, semantic: SemanticStatus, recognized: Array<Recognition>, typo_tolerant: boolean, name_typo: boolean, expanded_with: Array<string>, trace: Array<TraceStep>, 
/**
 * recommendations only
 */
recommendation?: RecommendationStatus, recommendation_version?: number, };

export type Recognition = { kind: RecognitionKind, slug: string, 
/**
 * as typed
 */
words: Array<string>, 
/**
 * the words misspell the avatar's name
 */
typo: boolean, };

export type RecognitionKind = "avatar" | "category";

export type Facets = { booth_categories: { [key in string]: number }, categories: { [key in string]: number }, features: { [key in string]: number }, 
/**
 * for a search that finds nothing, asked with `without`: what it finds without each group, in order
 */
wider_counts: Array<number>, };

export type OwnedAvatars = { 
/**
 * in the order registered; an avatar the catalogue no longer lists is left out
 */
items: Array<LinkedAvatar>, };

export type SavedSearch = { id: number, name: string, query: string, 
/**
 * null with `legacy_query`
 */
feed_url: string | null, 
/**
 * a search saved before version 1 that could not be read: its old query; `query` is empty
 */
legacy_query?: string, };
