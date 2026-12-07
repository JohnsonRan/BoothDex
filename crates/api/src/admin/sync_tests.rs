//! `ADMIN_USERNAMES` at startup: the roles it sets and the lines it writes.

use sqlx::PgPool;

use super::sync::{parse_admin_names, sync_admins};

#[test]
fn the_list_keeps_its_order_and_drops_blanks_case_and_repeats() {
    assert_eq!(parse_admin_names(None), None);
    assert_eq!(parse_admin_names(Some("")), Some(vec![]));
    assert_eq!(parse_admin_names(Some(" , ,")), Some(vec![]));
    assert_eq!(
        parse_admin_names(Some(" Zed, boss ,ZED,,Ann")),
        Some(vec!["zed".into(), "boss".into(), "ann".into()])
    );
}

/// The lines one sync writes, and every account's row version and flag after it. An `update` of a row writes a new
/// version even when the value stays the same, so an unchanged `xmin` shows that no row was written.
async fn sync(pool: &PgPool, list: Option<&str>) -> (Vec<String>, Vec<(String, String, bool)>) {
    let mut out = Vec::new();
    sync_admins(pool, parse_admin_names(list).as_deref(), &mut out)
        .await
        .unwrap();
    let lines = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let rows = sqlx::query_as(
        "select username, xmin::text, is_admin from users order by username collate \"C\"",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    (lines, rows)
}

fn flags(rows: &[(String, String, bool)]) -> Vec<(&str, bool)> {
    rows.iter()
        .map(|(name, _, admin)| (name.as_str(), *admin))
        .collect()
}

const GHOST: &str = "warn: ADMIN_USERNAMES lists ghost, which no account has; unlist it, register it, then list it again";

#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_start_logs_each_role_it_changes_and_nothing_else(pool: PgPool) {
    sqlx::query(
        "insert into users (username, email, display_name, password_hash, is_admin) values
           ('Ann', 'ann@example.test', 'Ann', 'x', false), ('Boss', 'boss@example.test', 'Boss', 'x', false),
           ('Deputy', 'deputy@example.test', 'Deputy', 'x', false), ('old_admin', 'old@example.test', 'Old', 'x', true)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, before) = sync(&pool, None).await;

    // unset: flags kept, no row written, nothing written
    let (lines, rows) = sync(&pool, None).await;
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(rows, before);

    // promotions, the revocation and the missing name, each once, sorted by username; then each change as made
    let (lines, changed) = sync(&pool, Some(" boss, DEPUTY ,boss,ghost,Ghost")).await;
    assert_eq!(
        lines,
        [
            "info: ADMIN_USERNAMES changing Boss to admin",
            "info: ADMIN_USERNAMES changing Deputy to admin",
            GHOST,
            "info: ADMIN_USERNAMES removing admin from old_admin",
            "info: ADMIN_USERNAMES made Boss an admin",
            "info: ADMIN_USERNAMES made Deputy an admin",
            "info: ADMIN_USERNAMES removed admin from old_admin",
        ]
    );
    assert_eq!(
        flags(&changed),
        [
            ("Ann", false),
            ("Boss", true),
            ("Deputy", true),
            ("old_admin", false)
        ]
    );
    assert_eq!(
        changed[0].1, before[0].1,
        "Ann was not an admin and stays one row version"
    );

    // the same list again: no row written and no info line; the missing name still warns
    let (lines, rows) = sync(&pool, Some(" boss, DEPUTY ,boss,ghost,Ghost")).await;
    assert_eq!(lines, [GHOST]);
    assert_eq!(rows, changed);

    // the same admins with every name present: nothing at all
    let (lines, rows) = sync(&pool, Some("deputy,boss")).await;
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(rows, changed);

    // set but empty: every admin revoked, each logged
    let (lines, rows) = sync(&pool, Some("")).await;
    assert_eq!(
        lines,
        [
            "info: ADMIN_USERNAMES removing admin from Boss",
            "info: ADMIN_USERNAMES removing admin from Deputy",
            "info: ADMIN_USERNAMES removed admin from Boss",
            "info: ADMIN_USERNAMES removed admin from Deputy",
        ]
    );
    assert_eq!(
        flags(&rows),
        [
            ("Ann", false),
            ("Boss", false),
            ("Deputy", false),
            ("old_admin", false)
        ]
    );
}

/// A log that refuses writes, or accepts them and then refuses the flush.
struct BrokenLog {
    fail_on_flush: bool,
}

impl std::io::Write for BrokenLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.fail_on_flush {
            Ok(buf.len())
        } else {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.fail_on_flush {
            Err(std::io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(())
        }
    }
}

/// A role change commits only once the line announcing it is out: when the log fails, the change rolls back, and the
/// next start makes and logs it.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_role_change_whose_line_cannot_be_written_is_rolled_back(pool: PgPool) {
    sqlx::query("insert into users (username, email, display_name, password_hash, is_admin) values ('boss', 'boss@example.test', 'Boss', 'x', false), ('old', 'old@example.test', 'Old', 'x', true)")
        .execute(&pool)
        .await
        .unwrap();
    let names = parse_admin_names(Some("boss"));
    for fail_on_flush in [false, true] {
        assert!(
            sync_admins(&pool, names.as_deref(), &mut BrokenLog { fail_on_flush })
                .await
                .is_err(),
            "flush {fail_on_flush}"
        );
        let (_, rows) = sync(&pool, None).await;
        assert_eq!(
            flags(&rows),
            [("boss", false), ("old", true)],
            "flush {fail_on_flush}"
        );
    }
    let (lines, rows) = sync(&pool, Some("boss")).await;
    assert_eq!(
        lines,
        [
            "info: ADMIN_USERNAMES changing boss to admin",
            "info: ADMIN_USERNAMES removing admin from old",
            "info: ADMIN_USERNAMES made boss an admin",
            "info: ADMIN_USERNAMES removed admin from old",
        ]
    );
    assert_eq!(flags(&rows), [("boss", true), ("old", false)]);
}

/// A commit that PostgreSQL refuses leaves the roles as they were, and no line reports a change as made.
#[sqlx::test(migrations = "../core/migrations")]
#[ignore = "requires PostgreSQL with pgvector"]
async fn a_refused_commit_reports_no_role_change_as_made(pool: PgPool) {
    sqlx::raw_sql(
        "insert into users (username, email, display_name, password_hash, is_admin) values ('boss', 'boss@example.test', 'Boss', 'x', false), ('old', 'old@example.test', 'Old', 'x', true);
         create function refuse_commit() returns trigger language plpgsql as $$ begin raise exception 'commit refused'; end $$;
         create constraint trigger refuse_commit after update on users deferrable initially deferred for each row execute function refuse_commit();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut out = Vec::new();
    let error = sync_admins(&pool, parse_admin_names(Some("boss")).as_deref(), &mut out)
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("commit refused"), "{error:#}");
    let lines: Vec<String> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines,
        [
            "info: ADMIN_USERNAMES changing boss to admin",
            "info: ADMIN_USERNAMES removing admin from old"
        ]
    );
    let (_, rows) = sync(&pool, None).await;
    assert_eq!(flags(&rows), [("boss", false), ("old", true)]);
}
