//! In-process routing tables.
//!
//! `by_account` and `by_city` sit behind one [`tokio::sync::RwLock`]. Callers
//! clone the senders they need and drop the guard before any `.await`.

use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::Arc;

use terra_core::domain::{AccountId, CityId};
use terra_core::ids::new_v7;
use tokio::sync::{RwLock, mpsc, watch};
use uuid::Uuid;

use crate::frames::MAX_WATCHED_CITIES;
use crate::state::Limits;

/// Bounded queue per socket. A full queue closes that socket with 1013.
pub(crate) const CHANNEL_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitKind {
    Ip,
    Account,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchError {
    TooMany,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseReason {
    Overflow,
    Shutdown,
    Gone,
    SessionRevoked,
    Silence,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ConnId(pub Uuid);

impl ConnId {
    pub(crate) fn get(self) -> Uuid {
        self.0
    }
}

#[derive(Clone)]
struct ConnSlot {
    id: ConnId,
    tx: mpsc::Sender<Arc<str>>,
}

struct ConnRecord {
    slot: ConnSlot,
    account: Option<AccountId>,
    ip: IpAddr,
    cities: Vec<CityId>,
    close: watch::Sender<Option<CloseReason>>,
}

struct Tables {
    by_account: HashMap<AccountId, Vec<ConnSlot>>,
    by_city: HashMap<CityId, Vec<ConnSlot>>,
    conns: HashMap<ConnId, ConnRecord>,
    ip_counts: HashMap<IpAddr, u32>,
    account_counts: HashMap<AccountId, u32>,
    live: u32,
}

impl Tables {
    fn remove(&mut self, id: ConnId, reason: CloseReason) -> Option<u32> {
        let record = self.conns.remove(&id)?;
        for city in record.cities {
            detach_city(&mut self.by_city, city, id);
        }
        if let Some(account) = record.account {
            let empty = self.by_account.get_mut(&account).is_some_and(|list| {
                list.retain(|slot| slot.id != id);
                list.is_empty()
            });
            if empty {
                self.by_account.remove(&account);
            }
            decrement(&mut self.account_counts, &account);
        }
        decrement(&mut self.ip_counts, &record.ip);
        self.live = self.live.saturating_sub(1);
        let _ = record.close.send(Some(reason));
        Some(self.live)
    }
}

fn detach_city(map: &mut HashMap<CityId, Vec<ConnSlot>>, city: CityId, id: ConnId) {
    let empty = map.get_mut(&city).is_some_and(|list| {
        list.retain(|slot| slot.id != id);
        list.is_empty()
    });
    if empty {
        map.remove(&city);
    }
}

fn decrement<K>(map: &mut HashMap<K, u32>, key: &K)
where
    K: Eq + Hash + Copy,
{
    let Some(count) = map.get(key).copied() else {
        return;
    };
    let next = count.saturating_sub(1);
    if next == 0 {
        map.remove(key);
    } else {
        map.insert(*key, next);
    }
}

pub(crate) struct Hub {
    inner: RwLock<Tables>,
    limits: Limits,
}

pub(crate) struct ConnHandle {
    pub id: ConnId,
    pub close: watch::Receiver<Option<CloseReason>>,
}

/// Drops the routing-table entry when the socket task ends, including when
/// the upgrade future is discarded before it runs.
pub(crate) struct Guard {
    hub: Arc<Hub>,
    id: ConnId,
    released: bool,
}

impl Guard {
    pub(crate) fn new(hub: Arc<Hub>, id: ConnId) -> Self {
        Self {
            hub,
            id,
            released: false,
        }
    }

    pub(crate) fn id(&self) -> ConnId {
        self.id
    }

    pub(crate) async fn watch(&self, cities: Vec<CityId>) -> Result<(), WatchError> {
        self.hub.set_watch(self.id, cities).await
    }

    pub(crate) fn hub(&self) -> Arc<Hub> {
        Arc::clone(&self.hub)
    }

    pub(crate) async fn release(mut self) {
        self.hub.disconnect(self.id).await;
        self.released = true;
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        let hub = Arc::clone(&self.hub);
        let id = self.id;
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                hub.disconnect(id).await;
            });
        }
    }
}

impl Hub {
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            inner: RwLock::new(Tables {
                by_account: HashMap::new(),
                by_city: HashMap::new(),
                conns: HashMap::new(),
                ip_counts: HashMap::new(),
                account_counts: HashMap::new(),
                live: 0,
            }),
            limits,
        }
    }

    pub(crate) async fn connection_count(&self) -> u32 {
        self.inner.read().await.live
    }

    /// Reserves a slot and returns the receiver the socket task reads.
    ///
    /// # Errors
    ///
    /// [`LimitKind`] when this IP or account is already at its cap.
    pub(crate) async fn connect(
        &self,
        account: Option<AccountId>,
        ip: IpAddr,
        tx: mpsc::Sender<Arc<str>>,
    ) -> Result<ConnHandle, LimitKind> {
        let mut tables = self.inner.write().await;
        let ip_count = tables.ip_counts.get(&ip).copied().unwrap_or(0);
        if ip_count >= self.limits.per_ip {
            return Err(LimitKind::Ip);
        }
        if let Some(account) = account {
            let account_count = tables.account_counts.get(&account).copied().unwrap_or(0);
            if account_count >= self.limits.per_account {
                return Err(LimitKind::Account);
            }
        }

        let id = ConnId(new_v7());
        let (close_tx, close_rx) = watch::channel(None);
        let slot = ConnSlot { id, tx };
        if let Some(account) = account {
            tables
                .by_account
                .entry(account)
                .or_default()
                .push(slot.clone());
            let count = tables.account_counts.entry(account).or_insert(0);
            *count = count.saturating_add(1);
        }
        let ip_entry = tables.ip_counts.entry(ip).or_insert(0);
        *ip_entry = ip_entry.saturating_add(1);
        tables.live = tables.live.saturating_add(1);
        let live = tables.live;
        tables.conns.insert(
            id,
            ConnRecord {
                slot,
                account,
                ip,
                cities: Vec::new(),
                close: close_tx,
            },
        );
        drop(tables);
        metrics::gauge!("terra_rt_connections").set(f64::from(live));
        Ok(ConnHandle {
            id,
            close: close_rx,
        })
    }

    pub(crate) async fn disconnect(&self, id: ConnId) {
        let Some(live) = self.inner.write().await.remove(id, CloseReason::Gone) else {
            return;
        };
        metrics::gauge!("terra_rt_connections").set(f64::from(live));
    }

    pub(crate) async fn owner(&self, id: ConnId) -> Option<(Option<AccountId>, IpAddr)> {
        let tables = self.inner.read().await;
        tables
            .conns
            .get(&id)
            .map(|record| (record.account, record.ip))
    }

    /// Replaces the city set. More than 9 distinct cities leaves the previous
    /// set in place.
    ///
    /// # Errors
    ///
    /// [`WatchError::TooMany`] or [`WatchError::Unknown`].
    pub(crate) async fn set_watch(
        &self,
        id: ConnId,
        cities: Vec<CityId>,
    ) -> Result<(), WatchError> {
        if cities.len() > MAX_WATCHED_CITIES {
            return Err(WatchError::TooMany);
        }
        let mut tables = self.inner.write().await;
        let (old, slot) = {
            let Some(record) = tables.conns.get(&id) else {
                return Err(WatchError::Unknown);
            };
            (record.cities.clone(), record.slot.clone())
        };
        if let Some(record) = tables.conns.get_mut(&id) {
            record.cities.clone_from(&cities);
        }
        for city in old {
            detach_city(&mut tables.by_city, city, id);
        }
        for city in cities {
            tables.by_city.entry(city).or_default().push(slot.clone());
        }
        Ok(())
    }

    pub(crate) async fn route_account(&self, account: AccountId, frame: Arc<str>) {
        let targets = {
            let tables = self.inner.read().await;
            tables.by_account.get(&account).cloned().unwrap_or_default()
        };
        self.deliver(targets, frame).await;
    }

    pub(crate) async fn route_city(&self, city: CityId, frame: Arc<str>) {
        let targets = {
            let tables = self.inner.read().await;
            tables.by_city.get(&city).cloned().unwrap_or_default()
        };
        self.deliver(targets, frame).await;
    }

    pub(crate) async fn route_all(&self, frame: Arc<str>) {
        let targets = {
            let tables = self.inner.read().await;
            tables
                .conns
                .values()
                .map(|record| record.slot.clone())
                .collect::<Vec<_>>()
        };
        self.deliver(targets, frame).await;
    }

    /// Tells every socket to close. The socket task removes its own row, so
    /// [`Self::until_idle`] can see the drain finish.
    pub(crate) async fn shutdown(&self) {
        let senders = {
            let tables = self.inner.read().await;
            tables
                .conns
                .values()
                .map(|record| record.close.clone())
                .collect::<Vec<_>>()
        };
        for sender in senders {
            let _ = sender.send(Some(CloseReason::Shutdown));
        }
    }

    pub(crate) async fn until_idle(&self) {
        loop {
            if self.inner.read().await.live == 0 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    async fn deliver(&self, targets: Vec<ConnSlot>, frame: Arc<str>) {
        let mut overflow = Vec::new();
        let mut closed = Vec::new();
        for slot in targets {
            match slot.tx.try_send(Arc::clone(&frame)) {
                Ok(()) => {
                    metrics::counter!("terra_rt_messages_routed_total").increment(1);
                }
                Err(mpsc::error::TrySendError::Full(_)) => overflow.push(slot.id),
                Err(mpsc::error::TrySendError::Closed(_)) => closed.push(slot.id),
            }
        }
        if overflow.is_empty() && closed.is_empty() {
            return;
        }
        if !overflow.is_empty() {
            let dropped = u64::try_from(overflow.len()).unwrap_or(u64::MAX);
            metrics::counter!("terra_rt_messages_dropped_total", "reason" => "overflow")
                .increment(dropped);
        }
        let live = {
            let mut tables = self.inner.write().await;
            for id in overflow {
                let _ = tables.remove(id, CloseReason::Overflow);
            }
            for id in closed {
                let _ = tables.remove(id, CloseReason::Gone);
            }
            tables.live
        };
        metrics::gauge!("terra_rt_connections").set(f64::from(live));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::wildcard_imports)]

    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    fn ip4(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, last))
    }

    async fn attach(
        hub: &Hub,
        account: Option<AccountId>,
        ip: IpAddr,
    ) -> (ConnHandle, mpsc::Receiver<Arc<str>>) {
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let handle = hub.connect(account, ip, tx).await.expect("connect");
        (handle, rx)
    }

    fn frame_eq(rx: &mut mpsc::Receiver<Arc<str>>, expected: &str) {
        let got = rx.try_recv().expect("frame");
        assert_eq!(&*got, expected);
    }

    #[tokio::test]
    async fn add_remove_and_account_routing() {
        let hub = Hub::new(Limits::default());
        let account = AccountId::from_uuid(new_v7());
        let other = AccountId::from_uuid(new_v7());
        let (handle, mut mine) = attach(&hub, Some(account), ip4(1)).await;
        let (_other_handle, mut other_rx) = attach(&hub, Some(other), ip4(2)).await;
        let (_anon, mut anon_rx) = attach(&hub, None, ip4(3)).await;

        hub.route_account(account, Arc::from("to-me")).await;
        frame_eq(&mut mine, "to-me");
        assert!(other_rx.try_recv().is_err());
        assert!(anon_rx.try_recv().is_err());

        hub.disconnect(handle.id).await;
        assert_eq!(hub.connection_count().await, 2);
        hub.route_account(account, Arc::from("after")).await;
        assert!(mine.try_recv().is_err());
    }

    #[tokio::test]
    async fn watch_set_replaces_previous_cities() {
        let hub = Hub::new(Limits::default());
        let (handle, mut rx) = attach(&hub, None, ip4(4)).await;
        let first = vec![CityId::new(1), CityId::new(2)];
        hub.set_watch(handle.id, first).await.expect("watch");
        hub.route_city(CityId::new(1), Arc::from("c1")).await;
        frame_eq(&mut rx, "c1");

        hub.set_watch(handle.id, vec![CityId::new(3)])
            .await
            .expect("replace");
        hub.route_city(CityId::new(1), Arc::from("old")).await;
        hub.route_city(CityId::new(2), Arc::from("old2")).await;
        hub.route_city(CityId::new(3), Arc::from("c3")).await;
        frame_eq(&mut rx, "c3");
        assert!(rx.try_recv().is_err());

        let ten: Vec<_> = (1..=10).map(CityId::new).collect();
        let err = hub.set_watch(handle.id, ten).await.expect_err("cap");
        assert_eq!(err, WatchError::TooMany);
        hub.route_city(CityId::new(3), Arc::from("still")).await;
        frame_eq(&mut rx, "still");
        let missing = hub
            .set_watch(ConnId(new_v7()), vec![CityId::new(1)])
            .await
            .expect_err("missing");
        assert_eq!(missing, WatchError::Unknown);
    }

    #[tokio::test]
    async fn overflow_drops_the_connection() {
        let hub = Hub::new(Limits::default());
        let (handle, rx) = attach(&hub, None, ip4(5)).await;
        for index in 0..CHANNEL_CAPACITY {
            let text: Arc<str> = Arc::from(format!("m{index}"));
            hub.route_all(text).await;
        }
        assert_eq!(hub.connection_count().await, 1);
        assert_eq!(rx.len(), CHANNEL_CAPACITY);
        hub.route_all(Arc::from("one-too-many")).await;
        assert_eq!(hub.connection_count().await, 0);
        assert_eq!(*handle.close.borrow(), Some(CloseReason::Overflow));
        hub.route_all(Arc::from("after-drop")).await;
        assert_eq!(rx.len(), CHANNEL_CAPACITY);
    }

    #[tokio::test]
    async fn ip_and_account_caps_reject() {
        let hub = Hub::new(Limits {
            per_ip: 1,
            per_account: 1,
        });
        let account = AccountId::from_uuid(new_v7());
        let (tx, _rx) = mpsc::channel(4);
        hub.connect(Some(account), ip4(10), tx)
            .await
            .expect("first");

        let (tx, _rx) = mpsc::channel(4);
        let Err(err) = hub.connect(None, ip4(10), tx).await else {
            panic!("same ip should be rejected")
        };
        assert_eq!(err, LimitKind::Ip);

        let (tx, _rx) = mpsc::channel(4);
        let Err(err) = hub
            .connect(Some(account), IpAddr::V6(Ipv6Addr::LOCALHOST), tx)
            .await
        else {
            panic!("same account should be rejected")
        };
        assert_eq!(err, LimitKind::Account);
    }

    #[tokio::test]
    async fn hazard_reaches_anonymous_and_accounts() {
        let hub = Hub::new(Limits::default());
        let account = AccountId::from_uuid(new_v7());
        let (_a, mut auth) = attach(&hub, Some(account), ip4(20)).await;
        let (_b, mut anon) = attach(&hub, None, ip4(21)).await;
        hub.route_all(Arc::from("hazard")).await;
        frame_eq(&mut auth, "hazard");
        frame_eq(&mut anon, "hazard");
    }
}
