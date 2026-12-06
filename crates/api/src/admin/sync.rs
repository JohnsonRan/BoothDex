//! `ADMIN_USERNAMES`: who is admin, set at every `api` start, with one log line per role it changes.

use std::io::Write;

use sqlx::PgPool;

/// The list as `ADMIN_USERNAMES` gives it: entries trimmed and lowercased, empty ones and repeats dropped, each name at
/// its first position. The order matters: the first name is the primary admin (`AppState::primary_admin`). None when
/// the variable is unset; admin flags are then left as they are.
pub fn parse_admin_names(list: Option<&str>) -> Option<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    for name in list?.split(',').map(|s| s.trim().to_lowercase()) {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    Some(names)
}

pub fn admin_names() -> Option<Vec<String>> {
    parse_admin_names(std::env::var("ADMIN_USERNAMES").ok().as_deref())
}

/// Makes exactly the accounts named in `names` admin. Writes one `info:` line per account it promotes or revokes and
/// one `warn:` line per listed name that no account has, sorted by username; a start that changes nothing writes no
/// row and, with every name present, no line.
///
/// The role changes and the missing-name lookup are one statement, and its transaction commits only once every line
/// is written and flushed: a role never changes without its line. A failure rolls the changes back, so the next start
/// makes and logs them again, and stops `api` before it serves anything.
pub async fn sync_admins(pool: &PgPool, names: Option<&[String]>, out: &mut impl Write) -> anyhow::Result<()> {
    let Some(names) = names else { return Ok(()) };
    let mut tx = pool.begin().await?;
    let rows: Vec<(String, Option<bool>)> = sqlx::query_as(
        "with changed as (
           update users set is_admin = (lower(username) = any($1))
            where is_admin is distinct from (lower(username) = any($1))
           returning username, is_admin
         )
         select name, admin from (
           select username as name, is_admin as admin from changed
           union all
           select n, null from unnest($1::text[]) n where not exists (select 1 from users where lower(username) = n)
         ) lines order by name collate \"C\"",
    )
    .bind(names)
    .fetch_all(&mut *tx)
    .await?;
    for (name, admin) in rows {
        match admin {
            Some(true) => writeln!(out, "info: ADMIN_USERNAMES made {name} an admin")?,
            Some(false) => writeln!(out, "info: ADMIN_USERNAMES removed admin from {name}")?,
            // registration refuses a listed name, so a typo or a name listed before its account exists stays unused
            None => writeln!(out, "warn: ADMIN_USERNAMES lists {name}, which no account has; unlist it, register it, then list it again")?,
        }
    }
    out.flush()?;
    tx.commit().await?;
    Ok(())
}
