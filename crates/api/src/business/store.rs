//! Transaction boundary.
//!
//! Production talks to Postgres through [`crate::store`]. Unit tests clone an in-memory [`world::World`]
//! until [`Store::commit`]. The stand-in is a task-local so it does not need a
//! field on [`AppState`](crate::state::AppState).

use std::marker::PhantomData;

#[cfg(test)]
use std::sync::{Arc, Mutex};

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use terra_core::domain::{AccountId, BusinessId, CityId, DailySlot, PlotId, PoiId};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

use super::model::{
    AccountSnap, AvatarSnap, BizSnap, Candidate, ChoiceOption, CitySnap, DiaryDay, HourSnap,
    PlotSnap, PoiSnap,
};
use crate::error::ApiError;
use crate::state::AppState;

#[cfg(test)]
use super::world::World;

#[cfg(test)]
tokio::task_local! {
    static MEM: Arc<Mutex<World>>;
}

/// Runs `fut` against a private copy of `world`. The copy is committed in place.
#[cfg(test)]
pub(crate) async fn run_mem<T>(
    world: World,
    fut: impl std::future::Future<Output = T>,
) -> (T, World) {
    let shared = Arc::new(Mutex::new(world));
    let value = MEM.scope(Arc::clone(&shared), fut).await;
    let world = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    (value, world)
}

/// Open transaction or test draft.
pub(crate) struct Store<'a> {
    _lt: PhantomData<&'a ()>,
    #[cfg(test)]
    draft: World,
    #[cfg(test)]
    committed: Arc<Mutex<World>>,
    #[cfg(not(test))]
    tx: crate::store::Tx<'a>,
}

macro_rules! via {
    ($self:ident, $draft:ident => $mem:expr, $tx:ident => $live:expr) => {{
        #[cfg(test)]
        {
            let $draft = &mut $self.draft;
            $mem
        }
        #[cfg(not(test))]
        {
            let $tx = &mut $self.tx;
            $live
        }
    }};
}

#[cfg_attr(test, allow(clippy::unused_async, clippy::unused_async_trait_impl))]
impl<'a> Store<'a> {
    /// Starts a transaction, or clones the stand-in world.
    pub(crate) async fn begin(state: &'a AppState) -> Result<Self, ApiError> {
        #[cfg(test)]
        {
            let _ = state;
            let committed = MEM
                .try_with(Arc::clone)
                .map_err(|_| super::fail::internal("business test has no world"))?;
            let draft = committed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            Ok(Self {
                _lt: PhantomData,
                draft,
                committed,
            })
        }
        #[cfg(not(test))]
        {
            let tx = state.db.tx().await.map_err(ApiError::from)?;
            Ok(Self {
                _lt: PhantomData,
                tx,
            })
        }
    }

    /// Commits. Dropping the store without this discards the draft.
    pub(crate) async fn commit(self) -> Result<(), ApiError> {
        #[cfg(test)]
        {
            let mut guard = self
                .committed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = self.draft;
            Ok(())
        }
        #[cfg(not(test))]
        {
            self.tx.commit().await.map_err(ApiError::from)
        }
    }

    pub(crate) async fn plot(&mut self, id: &PlotId) -> Result<Option<PlotSnap>, ApiError> {
        via!(self, draft => Ok(draft.plot_snap(id)), tx => super::live::plot(tx, id).await)
    }

    pub(crate) async fn account(&mut self, id: AccountId) -> Result<Option<AccountSnap>, ApiError> {
        via!(self, draft => Ok(draft.account_snap(id)), tx => super::live::account(tx, id).await)
    }

    pub(crate) async fn avatar(&mut self, id: AccountId) -> Result<Option<AvatarSnap>, ApiError> {
        via!(self, draft => Ok(draft.avatar_snap(id)), tx => super::live::avatar(tx, id).await)
    }

    pub(crate) async fn save_avatar(&mut self, avatar: &AvatarSnap) -> Result<(), ApiError> {
        #[cfg(test)]
        {
            self.draft.save_avatar(avatar);
            Ok(())
        }
        #[cfg(not(test))]
        {
            super::live::save_avatar(&mut self.tx, avatar).await
        }
    }

    pub(crate) async fn city(&mut self, id: CityId) -> Result<Option<CitySnap>, ApiError> {
        via!(self, draft => Ok(draft.city_snap(id)), tx => super::live::city(tx, id).await)
    }

    pub(crate) async fn reality(&mut self, country: &str) -> Result<RealitySnapshot, ApiError> {
        via!(
            self,
            draft => {
                let _ = country;
                Ok(draft.reality())
            },
            tx => super::live::reality(tx, country).await
        )
    }

    /// Burns `amount` centi-coins from the wallet. `amount == 0` is a no-op.
    ///
    /// `idem` is the request's base key; the ledger key of the leg is derived
    /// from it and `kind`. `Ok(false)` means that leg was already posted, so
    /// the request is a replay and nothing moved.
    pub(crate) async fn charge(
        &mut self,
        account: AccountId,
        amount: i64,
        idem: Uuid,
        kind: terra_core::domain::LedgerKind,
        city: CityId,
    ) -> Result<bool, ApiError> {
        via!(
            self,
            draft => {
                let _ = (kind, city);
                draft.charge(account, amount, idem).map(|()| true)
            },
            tx => super::live::charge(tx, account, amount, idem, kind, city).await
        )
    }

    /// Like [`Self::avatar`], taking the row lock first (`FOR UPDATE`). A
    /// second request for the same avatar waits here, then sees the first
    /// one's committed state, so a state check after this call is reliable.
    pub(crate) async fn avatar_for_update(
        &mut self,
        id: AccountId,
    ) -> Result<Option<AvatarSnap>, ApiError> {
        via!(
            self,
            draft => Ok(draft.avatar_snap(id)),
            tx => super::live::avatar_locked(tx, id, true).await
        )
    }

    pub(crate) async fn open_on_plot(
        &mut self,
        plot: &PlotId,
    ) -> Result<Option<BusinessId>, ApiError> {
        via!(self, draft => Ok(draft.open_on_plot(plot)), tx => super::live::open_on_plot(tx, plot).await)
    }

    pub(crate) async fn insert_business(&mut self, biz: &BizSnap) -> Result<(), ApiError> {
        via!(
            self,
            draft => {
                draft.insert_business(biz.clone());
                Ok(())
            },
            tx => super::live::insert_business(tx, biz).await
        )
    }

    pub(crate) async fn business(&mut self, id: BusinessId) -> Result<Option<BizSnap>, ApiError> {
        via!(self, draft => Ok(draft.business(id)), tx => super::live::business(tx, id).await)
    }

    pub(crate) async fn save_business(&mut self, biz: &BizSnap) -> Result<(), ApiError> {
        via!(
            self,
            draft => {
                draft.save_business(biz);
                Ok(())
            },
            tx => super::live::save_business(tx, biz).await
        )
    }

    pub(crate) async fn hourly(
        &mut self,
        id: BusinessId,
        now: DateTime<Utc>,
    ) -> Result<Vec<HourSnap>, ApiError> {
        via!(
            self,
            draft => {
                let _ = now;
                Ok(draft.hourly(id))
            },
            tx => super::live::hourly(tx, id, now).await
        )
    }

    pub(crate) async fn regulars(&mut self, id: BusinessId) -> Result<i64, ApiError> {
        via!(self, draft => Ok(draft.regulars(id)), tx => super::live::regulars(tx, id).await)
    }

    pub(crate) async fn employees(&mut self, id: BusinessId) -> Result<Vec<AccountId>, ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.employees(id))
        }
        #[cfg(not(test))]
        {
            super::live::employees(&mut self.tx, id).await
        }
    }

    pub(crate) async fn pois_on_plot(&mut self, plot: &PlotId) -> Result<Vec<PoiSnap>, ApiError> {
        via!(self, draft => Ok(draft.pois_on_plot(plot)), tx => super::live::pois_on_plot(tx, plot).await)
    }

    pub(crate) async fn poi(&mut self, id: &PoiId) -> Result<Option<PoiSnap>, ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.poi_snap(id))
        }
        #[cfg(not(test))]
        {
            super::live::poi(&mut self.tx, id).await
        }
    }

    pub(crate) async fn pois_within(
        &mut self,
        lon: f64,
        lat: f64,
        radius_m: f64,
    ) -> Result<Vec<PoiSnap>, ApiError> {
        via!(
            self,
            draft => Ok(draft.pois_within(lon, lat, radius_m)),
            tx => super::live::pois_within(tx, lon, lat, radius_m).await
        )
    }

    pub(crate) async fn nearest_office(
        &mut self,
        lon: f64,
        lat: f64,
    ) -> Result<Option<PoiId>, ApiError> {
        via!(
            self,
            draft => Ok(draft.nearest_poi(lon, lat, 100_000.0, |poi| {
                poi.plot_id.is_some() && poi.category.is_none() && poi.civic_kind.is_none()
            }).map(|poi| poi.poi_id)),
            tx => super::live::nearest_office(tx, lon, lat).await
        )
    }

    pub(crate) async fn candidates(&mut self, city: CityId) -> Result<Vec<Candidate>, ApiError> {
        via!(self, draft => Ok(draft.candidates(city)), tx => super::live::candidates(tx, city).await)
    }

    pub(crate) async fn visits(
        &mut self,
        account: AccountId,
        place: &str,
    ) -> Result<(i32, i16), ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.visits(account, place))
        }
        #[cfg(not(test))]
        {
            super::live::visits(&mut self.tx, account, place).await
        }
    }

    pub(crate) async fn places(
        &mut self,
        account: AccountId,
    ) -> Result<Vec<(String, i32, i16)>, ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.places(account))
        }
        #[cfg(not(test))]
        {
            super::live::places(&mut self.tx, account).await
        }
    }

    pub(crate) async fn locate(
        &mut self,
        place: &str,
    ) -> Result<Option<(String, String, f64, f64)>, ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.locate(place))
        }
        #[cfg(not(test))]
        {
            super::live::locate(&mut self.tx, place).await
        }
    }

    /// Inserts today's options when the slot is empty, then returns the stored row.
    pub(crate) async fn ensure_choice(
        &mut self,
        account: AccountId,
        day: NaiveDate,
        slot: DailySlot,
        options: Vec<ChoiceOption>,
    ) -> Result<(Vec<ChoiceOption>, Option<String>), ApiError> {
        #[cfg(test)]
        {
            if self.draft.choice(account, day, slot).is_none() {
                self.draft.save_choice(account, day, slot, options);
            }
            self.draft
                .choice(account, day, slot)
                .ok_or(ApiError::NotFound)
        }
        #[cfg(not(test))]
        {
            super::live::ensure_choice(&mut self.tx, account, day, slot, options).await
        }
    }

    pub(crate) async fn choose(
        &mut self,
        account: AccountId,
        day: NaiveDate,
        slot: DailySlot,
        option_id: &str,
    ) -> Result<(), ApiError> {
        via!(
            self,
            draft => draft.choose(account, day, slot, option_id),
            tx => super::live::choose(tx, account, day, slot, option_id).await
        )
    }

    pub(crate) async fn diary(
        &mut self,
        account: AccountId,
        from: NaiveDate,
    ) -> Result<Vec<DiaryDay>, ApiError> {
        via!(self, draft => Ok(draft.diary(account, from)), tx => super::live::diary(tx, account, from).await)
    }

    pub(crate) async fn stamps(
        &mut self,
        account: AccountId,
        city: CityId,
    ) -> Result<Vec<String>, ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.stamps(account, city))
        }
        #[cfg(not(test))]
        {
            super::live::stamps(&mut self.tx, account, city).await
        }
    }

    pub(crate) async fn friends(
        &mut self,
        account: AccountId,
    ) -> Result<Vec<(AccountId, String, i16, i32)>, ApiError> {
        #[cfg(test)]
        {
            Ok(self.draft.friends(account))
        }
        #[cfg(not(test))]
        {
            super::live::friends(&mut self.tx, account).await
        }
    }

    /// Makes sure the city has its state row and is on the tick's active list,
    /// as the tick does when a traveller arrives.
    pub(crate) async fn activate_city(
        &mut self,
        city: CityId,
        defaults: &terra_db::cities::CityDefaults,
    ) -> Result<(), ApiError> {
        via!(
            self,
            draft => {
                let _ = (draft, city, defaults);
                Ok(())
            },
            tx => super::live::activate_city(tx, city, defaults).await
        )
    }

    /// Appends one diary fact on `day`.
    pub(crate) async fn diary_fact(
        &mut self,
        account: AccountId,
        day: NaiveDate,
        fact: Value,
    ) -> Result<(), ApiError> {
        via!(
            self,
            draft => {
                draft.fact(account, day, fact);
                Ok(())
            },
            tx => super::live::diary_fact(tx, account, day, fact).await
        )
    }

    pub(crate) async fn notify(
        &mut self,
        account: AccountId,
        kind: &str,
        payload: Value,
    ) -> Result<(), ApiError> {
        via!(
            self,
            draft => {
                draft.notify(account, kind, payload.clone());
                Ok(())
            },
            tx => super::live::notify(tx, account, kind, &payload).await
        )
    }
}
