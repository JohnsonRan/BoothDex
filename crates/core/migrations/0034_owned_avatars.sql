-- The avatars an account owns, in the order it registered them (`/api/v1/me/avatars`, crates/api/src/account/owned.rs).
-- A deleted avatar leaves the lists it was on.

create table if not exists owned_avatars (
  user_id  bigint not null references users (id) on delete cascade,
  slug     text not null references avatars (slug) on delete cascade,
  position smallint not null check (position between 0 and 49),
  primary key (user_id, slug),
  unique (user_id, position)
);
