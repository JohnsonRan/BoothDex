-- A saved search's query becomes a query of version 1's `GET /api/v1/items` (docs/openapi.yaml, `SearchQuery`):
-- form-encoded, a list repeats its name, and version 1's names. Each stored query is rewritten with the meaning the
-- old parser (crates/api/src/params.rs and search_request.rs before version 1) gave it:
-- - the first 48 non-empty pairs count and the first occurrence of a name wins (the old parser also skipped a name
--   over 32 bytes, which none of the names read here is);
-- - a literal "+" splits a value into a list before percent-decoding, so "%2B" is a "+" inside a value;
-- - each list value is trimmed, cut to 100 characters and dropped when empty; a list keeps 10 values, `avatars` 50;
-- - a single value is its list joined by spaces, cut to 100 characters.
-- Searches of a personal view (`v=favourites`, `v=for-you`) are deleted (owner, 2026-12-04). A query whose values
-- are not UTF-8 once decoded keeps its text in `legacy_query`, with an empty query, so nothing is lost. Nothing is
-- truncated: a rewritten query may be longer than the old limit of 2000 characters.
-- The rewrite runs once: a table that has `legacy_query` was rewritten already.

-- percent_encoding::percent_decode_str: "%" and two hex digits is that byte, anything else stays; a result that is
-- not UTF-8, or holds a NUL, raises character_not_in_repertoire.
create or replace function pg_temp.old_decode(s text) returns text language plpgsql immutable as $$
declare
  b bytea := convert_to(s, 'UTF8');
  n int := length(b);
  hex text := '';
  i int := 0;
  c int;
begin
  while i < n loop
    c := get_byte(b, i);
    if c = 37 and i + 2 < n
       and encode(substring(b from i + 2 for 2), 'escape') ~ '^[0-9A-Fa-f]{2}$' then
      hex := hex || encode(substring(b from i + 2 for 2), 'escape');
      i := i + 3;
    else
      hex := hex || lpad(to_hex(c), 2, '0');
      i := i + 1;
    end if;
  end loop;
  return convert_from(decode(hex, 'hex'), 'UTF8');
end $$;

-- form_urlencoded::byte_serialize, as the site's URLSearchParams writes: letters, digits and "*-._" stay, a space is
-- "+", every other byte is "%XX".
create or replace function pg_temp.form_encode(s text) returns text language plpgsql immutable as $$
declare
  b bytea := convert_to(s, 'UTF8');
  out text := '';
  c int;
begin
  for i in 0 .. length(b) - 1 loop
    c := get_byte(b, i);
    if c between 48 and 57 or c between 65 and 90 or c between 97 and 122 or c in (42, 45, 46, 95) then
      out := out || chr(c);
    elsif c = 32 then
      out := out || '+';
    else
      out := out || '%' || upper(lpad(to_hex(c), 2, '0'));
    end if;
  end loop;
  return out;
end $$;

-- The old parser's list for one raw value: split on "+", each part decoded, trimmed of Unicode white space (Rust's
-- `str::trim`), cut to 100 characters, empty parts dropped, at most `cap` parts.
create or replace function pg_temp.old_list(raw text, cap int) returns text[] language sql immutable as $$
  select coalesce(array_agg(v order by n), '{}')
  from (
    select v, n
    from unnest(string_to_array(coalesce(raw, ''), '+')) with ordinality as p(part, n),
         lateral (select left(regexp_replace(pg_temp.old_decode(part),
                   '^[\u0009-\u000D \u0085   -     　]+|[\u0009-\u000D \u0085   -     　]+$',
                   '', 'g'), 100) as v) d
    where v <> ''
    order by n
    limit cap
  ) kept
$$;

-- The old parser's single value: the list joined by spaces, cut to 100 characters; null when the list is empty.
create or replace function pg_temp.old_one(raw text, cap int) returns text language sql immutable as $$
  select nullif(left(array_to_string(pg_temp.old_list(raw, cap), ' '), 100), '')
$$;

-- The version 1 query of an old one, or `personal` for a search of a personal view; `query` is null when a value the
-- old parser read is not UTF-8.
create or replace function pg_temp.v1_query(old text, out query text, out personal boolean) language plpgsql immutable as $$
declare
  raw jsonb := '{}';
  pair text;
  name text;
  parts text[] := '{}';
  v text;
  n bigint;
  one text;
begin
  personal := false;
  -- the first value under each name, still encoded
  for pair in select p from unnest(string_to_array(old, '&')) as p where p <> '' limit 48 loop
    begin
      name := pg_temp.old_decode(split_part(pair, '=', 1));
    exception when character_not_in_repertoire then
      name := null;
    end;
    if name is not null and not raw ? name then
      raw := raw || jsonb_build_object(name, case when position('=' in pair) > 0 then substr(pair, position('=' in pair) + 1) else '' end);
    end if;
  end loop;

  begin
    one := pg_temp.old_one(raw ->> 'v', 10);
    if one in ('favourites', 'for-you') then
      personal := true;
      return;
    end if;

    v := pg_temp.old_one(raw ->> 'q', 10);
    if v is not null then parts := parts || ('q=' || pg_temp.form_encode(v)); end if;
    if one = 'avatars' then
      parts := parts || 'kind=avatar'::text;
      v := pg_temp.old_one(raw ->> 'asup', 10);
      if v in ('all', 'unsupported') then parts := parts || ('avatar_support=' || v); end if;
    end if;
    v := pg_temp.old_one(raw ->> 'gender', 10);
    if v in ('female', 'male') then parts := parts || ('gender=' || v); end if;
    v := pg_temp.old_one(raw ->> 'adult', 10);
    v := case v when 'include' then 'all' when 'adult_only' then 'nsfw' when 'suggestive' then 'suggestive' end;
    if v is not null then parts := parts || ('content_rating=' || v); end if;

    -- lists, each value under the name again
    parts := parts || array(select 'avatar=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'avatars', 50)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'shop=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'authors', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'tag=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'tags', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'exclude_tag=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'extags', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'booth_tag=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'btags', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'exclude_booth_tag=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'exbtags', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'booth_category=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'bc', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'category=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'sc', 10)) with ordinality as l(x, i) order by i);
    parts := parts || array(select 'feature=' || pg_temp.form_encode(x) from unnest(pg_temp.old_list(raw ->> 'if', 10)) with ordinality as l(x, i) order by i);

    if pg_temp.old_one(raw ->> 'scp', 10) = '1' then parts := parts || 'primary_category=true'::text; end if;
    if pg_temp.old_one(raw ->> 'free', 10) = '1' then parts := parts || 'free=true'::text; end if;
    -- i32 as Rust parses it, leading zeros included; a bound at or below 0 is none
    v := pg_temp.old_one(raw ->> 'pmin', 10);
    if v ~ '^[+-]?0*[0-9]{1,10}$' and v::bigint between 1 and 2147483647 then parts := parts || ('price_min=' || v::bigint); end if;
    v := pg_temp.old_one(raw ->> 'pmax', 10);
    if v ~ '^[+-]?0*[0-9]{1,10}$' and v::bigint between 1 and 2147483647 then parts := parts || ('price_max=' || v::bigint); end if;
    v := pg_temp.old_one(raw ->> 'range', 10);
    if v in ('7d', '30d', '90d', '1y') then
      parts := parts || ('published_within=' || v);
    elsif v = 'custom' then
      -- either date, as typed: version 1 reads it with the same date parser
      v := pg_temp.old_one(raw ->> 'from', 10);
      if v is not null then parts := parts || ('published_after=' || pg_temp.form_encode(v)); end if;
      v := pg_temp.old_one(raw ->> 'to', 10);
      if v is not null then parts := parts || ('published_before=' || pg_temp.form_encode(v)); end if;
    end if;

    -- the old order: none, "relevant" and "recommended" by relevance, a name it knows, anything else trending
    v := pg_temp.old_one(raw ->> 'sort', 10);
    if v in ('newest', 'price', 'likes', 'title') then
      parts := parts || ('sort=' || v);
    elsif v is not null and v not in ('relevant', 'recommended') then
      parts := parts || 'sort=trending'::text;
    end if;
    if pg_temp.old_one(raw ->> 'dir', 10) = 'asc' then parts := parts || 'order=asc'::text; end if;
    -- usize as Rust parses it on 64 bits, leading zeros included; the old page size is clamped to 1..100, version 1's
    -- is read only inside it. A page past the last one meant the last page and means an empty one now, so a page of
    -- 19 digits or more, never within the catalogue, is left out.
    v := pg_temp.old_one(raw ->> 'page', 10);
    if v ~ '^\+?0*[0-9]{1,18}$' and v::bigint > 1 then parts := parts || ('page=' || v::bigint); end if;
    v := pg_temp.old_one(raw ->> 'pageSize', 10);
    if v ~ '^\+?0*[0-9]{1,20}$' and v::numeric <= 18446744073709551615 then
      n := least(greatest(v::numeric, 1), 100);
      if n <> 20 then parts := parts || ('per_page=' || n); end if;
    end if;

    if pg_temp.old_one(raw ->> 'sem', 10) = '0' then parts := parts || 'semantic=false'::text; end if;
    if pg_temp.old_one(raw ->> 'xl', 10) = '0' then parts := parts || 'expand=false'::text; end if;
    if pg_temp.old_one(raw ->> 'typo', 10) = '0' then parts := parts || 'typo=false'::text; end if;
  exception when character_not_in_repertoire then
    query := null;
    return;
  end;
  query := array_to_string(parts, '&');
end $$;

do $$
begin
  if exists (select from information_schema.columns
             where table_schema = current_schema() and table_name = 'saved_searches' and column_name = 'legacy_query') then
    return;
  end if;
  alter table saved_searches add column legacy_query text;

  create temp table migrated on commit drop as
    select s.id, r.query, r.personal from saved_searches s cross join lateral pg_temp.v1_query(s.query) r;
  delete from saved_searches s using migrated m where m.id = s.id and m.personal;
  update saved_searches s
     set legacy_query = case when m.query is null then s.query end,
         query = coalesce(m.query, '')
    from migrated m
   where m.id = s.id and not m.personal;
end $$;
