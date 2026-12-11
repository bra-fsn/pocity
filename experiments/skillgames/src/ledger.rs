//! Double-entry coin ledger with idempotent postings.
//!
//! Every posting moves coins from one account to another, so the sum of all
//! balances is always zero: coins are only created by a posting from `Faucet`
//! (the starting grant in this prototype) and only destroyed by a posting to `Sink`.
//! In the real game this is `terra-db`'s ledger table.

use std::collections::HashMap;

use serde::Serialize;

use crate::error::Error;
use crate::money::Coins;

/// A player's id within the prototype.
pub type PlayerId = u64;

/// A ledger account.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Account {
    /// Source of the starting grant (negative balance = coins minted).
    Faucet,
    /// The coin sink: the house cut is destroyed here.
    Sink,
    Player(PlayerId),
    /// Entry fees held for a tournament or duel (`t7`, `d3`).
    Escrow(String),
}

/// Why coins moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Grant,
    EntryFee,
    Prize,
    Refund,
    HouseCut,
    /// Pool remainder after integer division, also sunk.
    Rounding,
}

/// One immutable posting.
#[derive(Debug, Clone, PartialEq)]
pub struct Posting {
    pub seq: usize,
    pub key: String,
    pub from: Account,
    pub to: Account,
    pub amount: Coins,
    pub kind: Kind,
    pub at_ms: u64,
}

/// Result of a posting attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Posted {
    New,
    /// The idempotency key was already used with identical parameters.
    Replayed,
}

/// The ledger.
#[derive(Debug, Default)]
pub struct Ledger {
    postings: Vec<Posting>,
    balances: HashMap<Account, i64>,
    by_key: HashMap<String, usize>,
    by_player: HashMap<PlayerId, Vec<usize>>,
}

impl Ledger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn balance(&self, a: &Account) -> Coins {
        Coins(self.balances.get(a).copied().unwrap_or(0))
    }

    /// Post `amount` from `from` to `to`, once per `key`.
    ///
    /// # Errors
    /// [`Error::BadRequest`] for a non-positive amount, [`Error::InsufficientFunds`]
    /// when `from` (other than the faucet) cannot cover it, [`Error::KeyConflict`] when
    /// the key was used with different parameters.
    pub fn post(
        &mut self,
        key: &str,
        from: &Account,
        to: &Account,
        amount: Coins,
        kind: Kind,
        at_ms: u64,
    ) -> Result<Posted, Error> {
        if let Some(&i) = self.by_key.get(key) {
            let p = &self.postings[i];
            return if p.from == *from && p.to == *to && p.amount == amount && p.kind == kind {
                Ok(Posted::Replayed)
            } else {
                Err(Error::KeyConflict)
            };
        }
        if amount.0 <= 0 {
            return Err(Error::BadRequest("amount"));
        }
        if *from != Account::Faucet && self.balance(from).0 < amount.0 {
            return Err(Error::InsufficientFunds);
        }
        let new_to = self
            .balance(to)
            .0
            .checked_add(amount.0)
            .ok_or(Error::Overflow)?;
        let new_from = self
            .balance(from)
            .0
            .checked_sub(amount.0)
            .ok_or(Error::Overflow)?;
        self.balances.insert(from.clone(), new_from);
        self.balances.insert(to.clone(), new_to);
        let seq = self.postings.len();
        self.postings.push(Posting {
            seq,
            key: key.to_owned(),
            from: from.clone(),
            to: to.clone(),
            amount,
            kind,
            at_ms,
        });
        self.by_key.insert(key.to_owned(), seq);
        for acc in [from, to] {
            if let Account::Player(p) = acc {
                self.by_player.entry(*p).or_default().push(seq);
            }
        }
        Ok(Posted::New)
    }

    /// Sum of every balance. Always zero.
    #[must_use]
    pub fn checksum(&self) -> i64 {
        self.balances.values().sum()
    }

    /// Coins in circulation: everything except the faucet and the sink.
    #[must_use]
    pub fn circulating(&self) -> Coins {
        Coins(
            self.balances
                .iter()
                .filter(|(a, _)| !matches!(a, Account::Faucet | Account::Sink))
                .map(|(_, v)| *v)
                .sum(),
        )
    }

    /// Total coins destroyed so far (the sink balance).
    #[must_use]
    pub fn sunk(&self) -> Coins {
        self.balance(&Account::Sink)
    }

    /// A player's postings, newest last.
    pub fn player_postings(&self, p: PlayerId) -> impl Iterator<Item = &Posting> {
        self.by_player
            .get(&p)
            .into_iter()
            .flatten()
            .map(|&i| &self.postings[i])
    }

    /// Net coins the player put into games on the UTC day of `now_ms` (never negative).
    #[must_use]
    pub fn daily_net_loss(&self, p: PlayerId, now_ms: u64) -> Coins {
        let day = now_ms / 86_400_000;
        let me = Account::Player(p);
        let mut net = 0i64;
        for post in self
            .player_postings(p)
            .filter(|x| x.at_ms / 86_400_000 == day)
        {
            match post.kind {
                Kind::EntryFee if post.from == me => net = net.saturating_add(post.amount.0),
                Kind::Prize | Kind::Refund if post.to == me => {
                    net = net.saturating_sub(post.amount.0);
                }
                _ => {}
            }
        }
        Coins(net.max(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postings_are_conservative_and_idempotent() {
        let mut l = Ledger::new();
        let p = Account::Player(1);
        l.post(
            "g1",
            &Account::Faucet,
            &p,
            Coins::whole(100),
            Kind::Grant,
            0,
        )
        .unwrap();
        assert_eq!(
            l.post(
                "g1",
                &Account::Faucet,
                &p,
                Coins::whole(100),
                Kind::Grant,
                0
            )
            .unwrap(),
            Posted::Replayed
        );
        assert_eq!(l.balance(&p), Coins::whole(100));
        assert_eq!(l.checksum(), 0);
        assert!(matches!(
            l.post("g1", &Account::Faucet, &p, Coins::whole(5), Kind::Grant, 0),
            Err(Error::KeyConflict)
        ));
    }

    #[test]
    fn cannot_overdraw() {
        let mut l = Ledger::new();
        let r = l.post(
            "x",
            &Account::Player(1),
            &Account::Sink,
            Coins::whole(1),
            Kind::HouseCut,
            0,
        );
        assert!(matches!(r, Err(Error::InsufficientFunds)));
        assert_eq!(l.checksum(), 0);
    }

    #[test]
    fn daily_loss_counts_fees_net_of_prizes_and_refunds() {
        let mut l = Ledger::new();
        let me = Account::Player(1);
        let esc = Account::Escrow("t1".into());
        l.post(
            "g",
            &Account::Faucet,
            &me,
            Coins::whole(100),
            Kind::Grant,
            0,
        )
        .unwrap();
        l.post("f", &me, &esc, Coins::whole(40), Kind::EntryFee, 10)
            .unwrap();
        assert_eq!(l.daily_net_loss(1, 20), Coins::whole(40));
        l.post("p", &esc, &me, Coins::whole(15), Kind::Prize, 30)
            .unwrap();
        assert_eq!(l.daily_net_loss(1, 40), Coins::whole(25));
        // Next UTC day starts clean.
        assert_eq!(l.daily_net_loss(1, 90_000_000), Coins::ZERO);
    }
}
