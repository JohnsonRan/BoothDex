//! The job kinds, in one place. The worker dispatches on `JobKind` with an exhaustive `match`, and the API accepts
//! only these names. Tests check the copies that cannot import it: the newest `jobs_kind_check` migration here, and
//! `web/src/components/admin/types.ts` in `web/`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Incremental,
    Details,
    Refresh,
    Sweep,
    Enrich,
    Embed,
    Localize,
}

impl JobKind {
    pub const ALL: [JobKind; 7] = [
        Self::Incremental,
        Self::Details,
        Self::Refresh,
        Self::Sweep,
        Self::Enrich,
        Self::Embed,
        Self::Localize,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Incremental => "incremental",
            Self::Details => "details",
            Self::Refresh => "refresh",
            Self::Sweep => "sweep",
            Self::Enrich => "enrich",
            Self::Embed => "embed",
            Self::Localize => "localize",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// What one job option accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    /// true or false; false when omitted
    Flag,
    /// a whole number from `min` to `max`; `default` when omitted (`UNLIMITED`: no limit)
    Int { min: i64, max: i64, default: i64 },
}

/// The default of a limit whose omission means "no limit": `details` and `embed` stop when their work runs out.
pub const UNLIMITED: i64 = i64::MAX;

const fn int(min: i64, max: i64, default: i64) -> Bound {
    Bound::Int { min, max, default }
}

/// Every option a job kind takes, with its bounds and its default (owner defaults, 2026-12-06). This table is the only
/// list: requests outside it are refused (`check_params`), and stored values are bounded when a job runs.
/// The console's run dialog keeps a copy of the bounds it offers (`RUN_PARAMS`, web/src/components/admin/types.ts).
pub const PARAMS: &[(JobKind, &str, Bound)] = &[
    (JobKind::Incremental, "max_pages", int(1, 10_000, 40)),
    (JobKind::Incremental, "start_page", int(1, 10_000, 1)),
    (JobKind::Incremental, "full", Bound::Flag),
    (JobKind::Incremental, "delay_ms", int(300, 10_000, 700)),
    (JobKind::Details, "delay_ms", int(300, 10_000, 500)),
    (JobKind::Details, "limit", int(0, 1_000_000, UNLIMITED)),
    (JobKind::Refresh, "delay_ms", int(300, 10_000, 700)),
    (JobKind::Refresh, "batch", int(1, 5_000, 1_500)),
    (JobKind::Sweep, "delay_ms", int(300, 10_000, 800)),
    // the walk also stops at the listing's last page, about 3,400 in 2026
    (JobKind::Sweep, "max_pages", int(1, 10_000, 10_000)),
    (JobKind::Sweep, "max_confirm", int(0, 10_000, 3_000)),
    (JobKind::Enrich, "relink_only", Bound::Flag),
    (JobKind::Enrich, "batch", int(1, 5_000, 200)),
    (JobKind::Enrich, "concurrency", int(1, 16, 4)),
    (JobKind::Embed, "batch", int(1, 256, 64)),
    (JobKind::Embed, "concurrency", int(1, 16, 8)),
    (JobKind::Embed, "limit", int(0, 1_000_000, UNLIMITED)),
    (JobKind::Localize, "force", Bound::Flag),
    // 0 asks for no tag at all: the run translates names only
    (JobKind::Localize, "max_tags", int(0, 2_000, 400)),
];

fn bound(kind: JobKind, key: &str) -> Option<Bound> {
    PARAMS
        .iter()
        .find(|(k, name, _)| *k == kind && *name == key)
        .map(|p| p.2)
}

/// The check of a job's options as a request gives them (the console, `worker once`): `null` or an object holding only
/// the kind's options, each within its bounds. The message never repeats a key the table does not list.
pub fn check_params(kind: JobKind, params: &serde_json::Value) -> Result<(), String> {
    let options = match params {
        serde_json::Value::Null => return Ok(()),
        serde_json::Value::Object(o) => o,
        _ => return Err("options must be an object".into()),
    };
    for (key, value) in options {
        match bound(kind, key) {
            None => return Err(format!("unknown option for {}", kind.as_str())),
            Some(Bound::Flag) if !value.is_boolean() => {
                return Err(format!("{key} must be true or false"));
            }
            Some(Bound::Int { min, max, .. })
                if !value.as_i64().is_some_and(|v| (min..=max).contains(&v)) =>
            {
                return Err(format!("{key} must be a whole number from {min} to {max}"));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// A whole-number option as a job runs with it. Stored options are never rewritten, so a row from before `PARAMS`, or
/// an `enrich` chain that copies its parent's, can hold anything: the default stands in for an absent or unreadable
/// value, and the nearest bound for one outside the bounds. Panics on a key the kind does not list, which is a mistake
/// in the job's code.
pub fn int_param(kind: JobKind, params: &serde_json::Value, key: &str) -> i64 {
    let Some(Bound::Int { min, max, default }) = bound(kind, key) else {
        panic!("{key} is not a number option of {}", kind.as_str())
    };
    // a whole number past i64 is past every bound
    match params
        .get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|_| i64::MAX)))
    {
        Some(v) => v.clamp(min, max),
        None => default,
    }
}

/// A flag option as a job runs with it: false unless it is stored as `true`. Panics on a key the kind does not list.
pub fn flag_param(kind: JobKind, params: &serde_json::Value, key: &str) -> bool {
    assert_eq!(
        bound(kind, key),
        Some(Bound::Flag),
        "{key} is not a flag of {}",
        kind.as_str()
    );
    params
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

#[cfg(test)]
mod params_tests;

#[cfg(test)]
mod tests {
    use super::JobKind;

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    #[test]
    fn all_lists_every_variant() {
        // `as_str` is an exhaustive match, so it has one arm per variant; ALL must be as long
        let source = include_str!("jobs.rs");
        let arms = source
            .lines()
            .filter(|l| l.trim_start().starts_with("Self::") && l.contains("=> \""))
            .count();
        assert_eq!(JobKind::ALL.len(), arms);
    }

    #[test]
    fn names_round_trip() {
        for k in JobKind::ALL {
            assert_eq!(JobKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(JobKind::parse("x"), None);
    }

    #[test]
    fn kinds_match_the_newest_database_constraint() {
        // migrations already applied are never edited: the newest one that redefines the constraint lists every kind
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        let sql = files
            .iter()
            .rev()
            .map(|f| std::fs::read_to_string(f).unwrap())
            .find(|s| s.contains("add constraint jobs_kind_check"))
            .unwrap();
        let line = sql
            .lines()
            .find(|l| l.contains("add constraint jobs_kind_check"))
            .unwrap();
        let db = line
            .split('\x27')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect();
        assert_eq!(
            sorted(JobKind::ALL.iter().map(|k| k.as_str().to_owned()).collect()),
            sorted(db)
        );
    }
}
