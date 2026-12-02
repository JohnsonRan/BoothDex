use std::sync::Arc;

use roaring::RoaringBitmap;

use super::types::Trace;
use crate::error::Refusal;
use crate::recommend::{self, RecommendationStatus};
use crate::search_request::{SearchRequest, View};
use crate::snapshot::Snapshot;
use crate::{ApiError, AppState, account, catalog};

pub(super) enum AuthScope {
    None,
    Favourites(RoaringBitmap),
    ForYou(i64),
}

/// Checks session authentication and loads favourite item bitmaps before acquiring a search permit.
pub(super) async fn resolve_auth(
    s: &AppState,
    snap: &Snapshot,
    req: &SearchRequest,
    headers: &axum::http::HeaderMap,
    trace: &mut Trace,
) -> Result<AuthScope, ApiError> {
    match req.view {
        View::Favourites => {
            let u = account::current_user(&s.pool, headers).await?.ok_or(Refusal::SignInRequired)?;
            let f = snap.catalog.docs_for(&account::favourite_ids(s, u.id).await?);
            trace.step("favourites");
            Ok(AuthScope::Favourites(f))
        }
        View::ForYou => {
            let u = account::current_user(&s.pool, headers).await?.ok_or(Refusal::SignInRequired)?;
            Ok(AuthScope::ForYou(u.id))
        }
        _ => Ok(AuthScope::None),
    }
}

pub(super) struct SearchScope {
    favourites: Option<RoaringBitmap>,
    rec: Option<Arc<recommend::Recommended>>,
}

impl SearchScope {
    /// Resolves user-scoped recommendation candidates after acquiring a search execution permit.
    pub(super) async fn resolve(
        auth: AuthScope,
        s: &AppState,
        snap: &Arc<Snapshot>,
        req: &SearchRequest,
        now: i64,
        trace: &mut Trace,
    ) -> Result<Self, ApiError> {
        match auth {
            AuthScope::None => Ok(Self { favourites: None, rec: None }),
            AuthScope::Favourites(f) => Ok(Self { favourites: Some(f), rec: None }),
            AuthScope::ForYou(uid) => {
                let rec = recommend::for_user(s, snap, uid, req.adult, now).await?;
                trace.step("recommend");
                Ok(Self { favourites: None, rec: Some(rec) })
            }
        }
    }

    pub(super) fn as_catalog_scope(&self) -> Option<catalog::Scope<'_>> {
        match (&self.favourites, &self.rec) {
            (Some(f), _) => Some(catalog::Scope::Favourites(f)),
            (_, Some(r)) => Some(catalog::Scope::ForYou(&r.data)),
            _ => None,
        }
    }

    pub(super) fn recommendation_status(&self) -> RecommendationStatus {
        self.rec.as_ref().map_or(RecommendationStatus::Off, |r| r.status)
    }

    pub(super) fn recommendation_version(&self) -> Option<u64> {
        self.rec.as_ref().filter(|r| r.version > 0).map(|r| r.version)
    }
}
