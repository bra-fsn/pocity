//! The game hall engine: players, attempts, tournaments, duels, settlement.
//!
//! Pure state machine. Every method takes `now_ms` explicitly so tests are
//! deterministic. The HTTP layer wraps one `Engine` in a mutex and never holds it
//! across an `.await`.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde_json::{Value, json};

use crate::error::Error;
use crate::fairness::{Seed, verify_reveal};
use crate::games::{Game, Puzzle, timing};
use crate::ledger::{Account, Kind, Ledger, PlayerId};
use crate::money::Coins;
use crate::payout::{DEFAULT_WEIGHTS, split_pool};

/// Source of fresh seeds and tokens. Production reads the OS; tests count.
pub type Seeder = Box<dyn FnMut() -> Result<Seed, Error> + Send>;

const DAY_MS: u64 = 86_400_000;
const MAX_OPEN_DUELS_PER_PLAYER: usize = 3;

/// All tunables. Defaults are prototype values; real values belong in `config/`.
#[derive(Debug, Clone)]
pub struct Config {
    pub start_balance: Coins,
    /// House cut in basis points of every pool (the coin sink).
    pub cut_bp: u32,
    pub tournament_fees: Vec<Coins>,
    pub window_ms: u64,
    pub min_players: usize,
    pub weights: Vec<u32>,
    pub min_stake: Coins,
    pub max_stake: Coins,
    pub daily_loss_cap: Coins,
    pub duel_open_ttl_ms: u64,
    pub duel_play_ttl_ms: u64,
    pub max_duels_per_pair_per_day: usize,
    pub rate_limit_per_min: usize,
    pub grace_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            start_balance: Coins::whole(1_000),
            cut_bp: 1_000,
            tournament_fees: vec![Coins::whole(20), Coins::whole(100)],
            window_ms: 180_000,
            min_players: 3,
            weights: DEFAULT_WEIGHTS.to_vec(),
            min_stake: Coins::whole(5),
            max_stake: Coins::whole(100),
            daily_loss_cap: Coins::whole(300),
            duel_open_ttl_ms: 600_000,
            duel_play_ttl_ms: 600_000,
            max_duels_per_pair_per_day: 1,
            rate_limit_per_min: 90,
            grace_ms: 3_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Solo,
    Tournament(u64),
    Duel(u64),
}

#[derive(Debug, Clone)]
struct Outcome {
    points: u32,
    submitted_ms: u64,
    key: String,
    detail: Value,
}

#[derive(Debug, Clone)]
enum AttemptState {
    Pending,
    Started { start_ms: u64, deadline_ms: u64 },
    Done(Outcome),
    Expired,
}

impl AttemptState {
    const fn label(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Started { .. } => "started",
            Self::Done(_) => "done",
            Self::Expired => "expired",
        }
    }
}

#[derive(Debug)]
struct Attempt {
    player: PlayerId,
    game: Game,
    source: Source,
    state: AttemptState,
    solo_seed: Option<Seed>,
}

#[derive(Debug)]
struct Player {
    name: String,
    token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Open,
    Closing,
    Settled,
    Cancelled,
}

#[derive(Debug, Clone)]
struct Standing {
    rank: usize,
    player: PlayerId,
    points: u32,
    prize: Coins,
}

#[derive(Debug)]
struct Tournament {
    game: Game,
    fee: Coins,
    cut_bp: u32,
    seed: Seed,
    commit: String,
    closes_ms: u64,
    settle_ms: u64,
    /// `(player, attempt id)` in entry order.
    entries: Vec<(PlayerId, u64)>,
    entry_keys: HashMap<PlayerId, String>,
    done: Option<TournamentResult>,
}

#[derive(Debug)]
struct TournamentResult {
    cancelled: Option<&'static str>,
    standings: Vec<Standing>,
    cut: Coins,
    remainder: Coins,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DuelState {
    Open,
    Active,
    Settled,
    Cancelled,
}

#[derive(Debug)]
struct DuelResult {
    winner: Option<PlayerId>,
    points: (Option<u32>, Option<u32>),
    prize: Coins,
    cut: Coins,
    note: &'static str,
}

#[derive(Debug)]
struct Duel {
    game: Game,
    stake: Coins,
    seed: Seed,
    commit: String,
    creator: PlayerId,
    opponent: Option<PlayerId>,
    attempts: (u64, Option<u64>),
    state: DuelState,
    accepted_ms: Option<u64>,
    expires_ms: u64,
    create_key: String,
    accept_key: Option<String>,
    result: Option<DuelResult>,
}

/// The whole prototype state.
pub struct Engine {
    cfg: Config,
    seeder: Seeder,
    ledger: Ledger,
    players: BTreeMap<PlayerId, Player>,
    tokens: HashMap<String, PlayerId>,
    attempts: BTreeMap<u64, Attempt>,
    tournaments: BTreeMap<u64, Tournament>,
    duels: BTreeMap<u64, Duel>,
    next_id: u64,
    hits: HashMap<PlayerId, VecDeque<u64>>,
}

const ADJECTIVES: [&str; 8] = [
    "Brisk", "Quiet", "Plain", "Sharp", "Steady", "Nimble", "Calm", "Bold",
];
const NOUNS: [&str; 8] = [
    "Tram", "Courier", "Baker", "Pigeon", "Ferry", "Lamp", "Cart", "Kite",
];

impl Engine {
    #[must_use]
    pub fn new(cfg: Config, seeder: Seeder) -> Self {
        Self {
            cfg,
            seeder,
            ledger: Ledger::new(),
            players: BTreeMap::new(),
            tokens: HashMap::new(),
            attempts: BTreeMap::new(),
            tournaments: BTreeMap::new(),
            duels: BTreeMap::new(),
            next_id: 1,
            hits: HashMap::new(),
        }
    }

    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.cfg
    }

    #[must_use]
    pub const fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    fn id(&mut self) -> u64 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }

    fn seed(&mut self) -> Result<Seed, Error> {
        (self.seeder)()
    }

    // ---- players ----------------------------------------------------------------

    /// Find the player for a session token, or create one with the starting grant.
    ///
    /// # Errors
    /// Entropy or ledger failures.
    pub fn session(&mut self, token: Option<&str>, now: u64) -> Result<(PlayerId, bool), Error> {
        if let Some(&pid) = token.and_then(|t| self.tokens.get(t)) {
            return Ok((pid, false));
        }
        Ok((self.new_player(now)?, true))
    }

    /// Create a player with the starting grant.
    ///
    /// # Errors
    /// Entropy or ledger failures.
    pub fn new_player(&mut self, now: u64) -> Result<PlayerId, Error> {
        let pid = self.id();
        let token = self.seed()?.to_hex();
        let a = ADJECTIVES[usize::try_from(pid).unwrap_or(0) % ADJECTIVES.len()];
        let n = NOUNS[usize::try_from(pid / 3).unwrap_or(0) % NOUNS.len()];
        let name = format!("{a} {n} {pid}");
        self.ledger.post(
            &format!("grant:{pid}"),
            &Account::Faucet,
            &Account::Player(pid),
            self.cfg.start_balance,
            Kind::Grant,
            now,
        )?;
        self.tokens.insert(token.clone(), pid);
        self.players.insert(pid, Player { name, token });
        Ok(pid)
    }

    #[must_use]
    pub fn token_of(&self, pid: PlayerId) -> Option<&str> {
        self.players.get(&pid).map(|p| p.token.as_str())
    }

    fn name(&self, pid: PlayerId) -> String {
        self.players
            .get(&pid)
            .map_or_else(|| "?".into(), |p| p.name.clone())
    }

    fn balance(&self, pid: PlayerId) -> Coins {
        self.ledger.balance(&Account::Player(pid))
    }

    fn guard(&mut self, pid: PlayerId, now: u64) -> Result<(), Error> {
        let q = self.hits.entry(pid).or_default();
        while q.front().is_some_and(|t| now.saturating_sub(*t) > 60_000) {
            q.pop_front();
        }
        if q.len() >= self.cfg.rate_limit_per_min {
            return Err(Error::RateLimited);
        }
        q.push_back(now);
        Ok(())
    }

    /// Common stake checks for a tournament entry or duel stake.
    fn check_stake(&self, pid: PlayerId, stake: Coins, now: u64) -> Result<(), Error> {
        if stake < self.cfg.min_stake {
            return Err(Error::StakeTooLow);
        }
        if stake > self.cfg.max_stake {
            return Err(Error::StakeTooHigh);
        }
        let loss = self.ledger.daily_net_loss(pid, now).checked_add(stake)?;
        if loss > self.cfg.daily_loss_cap {
            return Err(Error::DailyLossCap);
        }
        if self.balance(pid) < stake {
            return Err(Error::InsufficientFunds);
        }
        Ok(())
    }

    fn new_attempt(
        &mut self,
        player: PlayerId,
        game: Game,
        source: Source,
        solo: Option<Seed>,
    ) -> u64 {
        let id = self.id();
        self.attempts.insert(
            id,
            Attempt {
                player,
                game,
                source,
                state: AttemptState::Pending,
                solo_seed: solo,
            },
        );
        id
    }

    // ---- tournaments --------------------------------------------------------------

    fn phase(&self, t: &Tournament, now: u64) -> Phase {
        match &t.done {
            Some(r) if r.cancelled.is_some() => Phase::Cancelled,
            Some(_) => Phase::Settled,
            None if now < t.closes_ms => Phase::Open,
            None => Phase::Closing,
        }
    }

    /// Periodic housekeeping: settle due tournaments and duels, keep one open
    /// tournament per game and fee tier.
    ///
    /// # Errors
    /// Entropy or ledger failures.
    pub fn tick(&mut self, now: u64) -> Result<(), Error> {
        let due: Vec<u64> = self
            .tournaments
            .iter()
            .filter(|(_, t)| t.done.is_none() && now >= t.settle_ms)
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.settle_tournament(id, now)?;
        }
        let duel_ids: Vec<u64> = self.duels.keys().copied().collect();
        for id in duel_ids {
            self.settle_duel_if_due(id, now)?;
        }
        for game in Game::ALL {
            for fee in self.cfg.tournament_fees.clone() {
                let open = self
                    .tournaments
                    .values()
                    .any(|t| t.game == game && t.fee == fee && now < t.closes_ms);
                if !open {
                    self.open_tournament(game, fee, now)?;
                }
            }
        }
        Ok(())
    }

    fn open_tournament(&mut self, game: Game, fee: Coins, now: u64) -> Result<u64, Error> {
        let seed = self.seed()?;
        let id = self.id();
        let closes_ms = now + self.cfg.window_ms;
        self.tournaments.insert(
            id,
            Tournament {
                game,
                fee,
                cut_bp: self.cfg.cut_bp,
                commit: seed.commit(),
                seed,
                closes_ms,
                settle_ms: closes_ms + game.time_limit_ms() + self.cfg.grace_ms,
                entries: Vec::new(),
                entry_keys: HashMap::new(),
                done: None,
            },
        );
        Ok(id)
    }

    /// Pay the entry fee and get an attempt.
    ///
    /// # Errors
    /// Window, stake, loss cap, funds, duplicate-entry and rate-limit errors.
    pub fn enter_tournament(
        &mut self,
        pid: PlayerId,
        tid: u64,
        key: &str,
        now: u64,
    ) -> Result<Value, Error> {
        self.guard(pid, now)?;
        if key.is_empty() || key.len() > 80 {
            return Err(Error::BadRequest("idempotency_key"));
        }
        let t = self
            .tournaments
            .get(&tid)
            .ok_or(Error::NotFound("tournament"))?;
        if let Some(prev) = t.entry_keys.get(&pid) {
            // Replay of the same request returns the same attempt; anything else is a second entry.
            if prev == key {
                let aid = t.entries.iter().find(|(p, _)| *p == pid).map(|(_, a)| *a);
                return Ok(json!({ "attempt_id": aid, "replayed": true }));
            }
            return Err(Error::AlreadyEntered);
        }
        if self.phase(t, now) != Phase::Open {
            return Err(Error::WindowClosed);
        }
        let (fee, game) = (t.fee, t.game);
        self.check_stake(pid, fee, now)?;
        self.ledger.post(
            &format!("t{tid}:fee:{pid}"),
            &Account::Player(pid),
            &Account::Escrow(format!("t{tid}")),
            fee,
            Kind::EntryFee,
            now,
        )?;
        let aid = self.new_attempt(pid, game, Source::Tournament(tid), None);
        if let Some(t) = self.tournaments.get_mut(&tid) {
            t.entries.push((pid, aid));
            t.entry_keys.insert(pid, key.to_owned());
        }
        Ok(json!({ "attempt_id": aid, "replayed": false }))
    }

    fn settle_tournament(&mut self, tid: u64, now: u64) -> Result<(), Error> {
        let Some(t) = self.tournaments.get(&tid) else {
            return Err(Error::NotFound("tournament"));
        };
        if t.done.is_some() {
            return Ok(());
        }
        let fee = t.fee;
        let cut_bp = t.cut_bp;
        let entries = t.entries.clone();
        let escrow = Account::Escrow(format!("t{tid}"));

        // Unfinished attempts forfeit: zero points, ranked last.
        let mut rows: Vec<(PlayerId, u32, u64, usize)> = Vec::new();
        for (order, (pid, aid)) in entries.iter().enumerate() {
            let (points, at) = match self.attempts.get_mut(aid) {
                Some(a) => match &a.state {
                    AttemptState::Done(o) => (o.points, o.submitted_ms),
                    _ => {
                        a.state = AttemptState::Expired;
                        (0, u64::MAX)
                    }
                },
                None => (0, u64::MAX),
            };
            rows.push((*pid, points, at, order));
        }
        // Best points first; ties go to the earlier submission, then to the earlier entry.
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));

        let n = entries.len();
        let scored = rows.iter().filter(|r| r.1 > 0).count();
        let cancel = if n < self.cfg.min_players {
            Some("not_enough_players")
        } else if scored == 0 {
            Some("no_scores")
        } else {
            None
        };

        let result = if let Some(reason) = cancel {
            for (pid, _) in &entries {
                self.ledger.post(
                    &format!("t{tid}:refund:{pid}"),
                    &escrow,
                    &Account::Player(*pid),
                    fee,
                    Kind::Refund,
                    now,
                )?;
            }
            TournamentResult {
                cancelled: Some(reason),
                standings: Vec::new(),
                cut: Coins::ZERO,
                remainder: Coins::ZERO,
            }
        } else {
            let pool = fee.times(i64::try_from(n).map_err(|_| Error::Overflow)?)?;
            let split = split_pool(
                pool,
                cut_bp,
                &self.cfg.weights,
                scored.min(self.cfg.weights.len()),
            )?;
            if split.cut.0 > 0 {
                self.ledger.post(
                    &format!("t{tid}:cut"),
                    &escrow,
                    &Account::Sink,
                    split.cut,
                    Kind::HouseCut,
                    now,
                )?;
            }
            if split.remainder.0 > 0 {
                self.ledger.post(
                    &format!("t{tid}:rem"),
                    &escrow,
                    &Account::Sink,
                    split.remainder,
                    Kind::Rounding,
                    now,
                )?;
            }
            let mut standings = Vec::new();
            for (i, (pid, points, _, _)) in rows.iter().enumerate() {
                let prize = split.prizes.get(i).copied().unwrap_or(Coins::ZERO);
                if prize.0 > 0 {
                    self.ledger.post(
                        &format!("t{tid}:prize:{i}"),
                        &escrow,
                        &Account::Player(*pid),
                        prize,
                        Kind::Prize,
                        now,
                    )?;
                }
                standings.push(Standing {
                    rank: i + 1,
                    player: *pid,
                    points: *points,
                    prize,
                });
            }
            TournamentResult {
                cancelled: None,
                standings,
                cut: split.cut,
                remainder: split.remainder,
            }
        };
        if let Some(t) = self.tournaments.get_mut(&tid) {
            t.done = Some(result);
        }
        tracing::info!(tournament = tid, players = n, "tournament settled");
        Ok(())
    }

    // ---- duels --------------------------------------------------------------------

    /// Open a duel challenge and escrow the stake.
    ///
    /// # Errors
    /// Stake, loss cap, funds, rate-limit and too-many-open errors.
    pub fn create_duel(
        &mut self,
        pid: PlayerId,
        game: Game,
        stake: Coins,
        key: &str,
        now: u64,
    ) -> Result<Value, Error> {
        self.guard(pid, now)?;
        if key.is_empty() || key.len() > 80 {
            return Err(Error::BadRequest("idempotency_key"));
        }
        if let Some((id, d)) = self
            .duels
            .iter()
            .find(|(_, d)| d.creator == pid && d.create_key == key)
        {
            return Ok(json!({ "duel_id": id, "attempt_id": d.attempts.0, "replayed": true }));
        }
        let open = self
            .duels
            .values()
            .filter(|d| d.creator == pid && d.state == DuelState::Open)
            .count();
        if open >= MAX_OPEN_DUELS_PER_PLAYER {
            return Err(Error::WrongState("too_many_open_duels"));
        }
        self.check_stake(pid, stake, now)?;
        let seed = self.seed()?;
        let did = self.id();
        self.ledger.post(
            &format!("d{did}:stake:{pid}"),
            &Account::Player(pid),
            &Account::Escrow(format!("d{did}")),
            stake,
            Kind::EntryFee,
            now,
        )?;
        let aid = self.new_attempt(pid, game, Source::Duel(did), None);
        self.duels.insert(
            did,
            Duel {
                game,
                stake,
                commit: seed.commit(),
                seed,
                creator: pid,
                opponent: None,
                attempts: (aid, None),
                state: DuelState::Open,
                accepted_ms: None,
                expires_ms: now + self.cfg.duel_open_ttl_ms,
                create_key: key.to_owned(),
                accept_key: None,
                result: None,
            },
        );
        Ok(json!({ "duel_id": did, "attempt_id": aid, "replayed": false }))
    }

    /// Accept an open duel.
    ///
    /// # Errors
    /// Self-duel, pair limit, state, stake and funds errors.
    pub fn accept_duel(
        &mut self,
        pid: PlayerId,
        did: u64,
        key: &str,
        now: u64,
    ) -> Result<Value, Error> {
        self.guard(pid, now)?;
        if key.is_empty() || key.len() > 80 {
            return Err(Error::BadRequest("idempotency_key"));
        }
        let d = self.duels.get(&did).ok_or(Error::NotFound("duel"))?;
        if d.opponent == Some(pid) {
            return if d.accept_key.as_deref() == Some(key) {
                Ok(json!({ "duel_id": did, "attempt_id": d.attempts.1, "replayed": true }))
            } else {
                Err(Error::AlreadyEntered)
            };
        }
        if d.state != DuelState::Open || now >= d.expires_ms {
            return Err(Error::WrongState("duel_not_open"));
        }
        if d.creator == pid {
            return Err(Error::SelfDuel);
        }
        let (creator, stake, game) = (d.creator, d.stake, d.game);
        // Collusion guard: the same two accounts may not keep dueling.
        let recent = self
            .duels
            .values()
            .filter(|x| matches!(x.state, DuelState::Active | DuelState::Settled))
            .filter(|x| {
                x.accepted_ms
                    .is_some_and(|t| now.saturating_sub(t) < DAY_MS)
                    && ((x.creator == creator && x.opponent == Some(pid))
                        || (x.creator == pid && x.opponent == Some(creator)))
            })
            .count();
        if recent >= self.cfg.max_duels_per_pair_per_day {
            return Err(Error::PairLimit);
        }
        self.check_stake(pid, stake, now)?;
        self.ledger.post(
            &format!("d{did}:stake:{pid}"),
            &Account::Player(pid),
            &Account::Escrow(format!("d{did}")),
            stake,
            Kind::EntryFee,
            now,
        )?;
        let aid = self.new_attempt(pid, game, Source::Duel(did), None);
        let play_ttl = self.cfg.duel_play_ttl_ms;
        if let Some(d) = self.duels.get_mut(&did) {
            d.opponent = Some(pid);
            d.attempts.1 = Some(aid);
            d.state = DuelState::Active;
            d.accepted_ms = Some(now);
            d.expires_ms = now + play_ttl;
            d.accept_key = Some(key.to_owned());
        }
        Ok(json!({ "duel_id": did, "attempt_id": aid, "replayed": false }))
    }

    fn settle_duel_if_due(&mut self, did: u64, now: u64) -> Result<(), Error> {
        let Some(d) = self.duels.get(&did) else {
            return Ok(());
        };
        let escrow = Account::Escrow(format!("d{did}"));
        let (stake, creator, cut_bp) = (d.stake, d.creator, self.cfg.cut_bp);
        match d.state {
            DuelState::Settled | DuelState::Cancelled => Ok(()),
            DuelState::Open => {
                if now < d.expires_ms {
                    return Ok(());
                }
                self.ledger.post(
                    &format!("d{did}:refund:{creator}"),
                    &escrow,
                    &Account::Player(creator),
                    stake,
                    Kind::Refund,
                    now,
                )?;
                if let Some(d) = self.duels.get_mut(&did) {
                    d.state = DuelState::Cancelled;
                    d.result = Some(DuelResult {
                        winner: None,
                        points: (None, None),
                        prize: Coins::ZERO,
                        cut: Coins::ZERO,
                        note: "nobody_accepted",
                    });
                }
                Ok(())
            }
            DuelState::Active => {
                let (Some(opp), Some(a2)) = (d.opponent, d.attempts.1) else {
                    return Ok(());
                };
                let a1 = d.attempts.0;
                let pts = |s: &Self, aid: u64| match s.attempts.get(&aid).map(|a| &a.state) {
                    Some(AttemptState::Done(o)) => Some(o.points),
                    _ => None,
                };
                let (p1, p2) = (pts(self, a1), pts(self, a2));
                let both = p1.is_some() && p2.is_some();
                let due = now >= d.expires_ms;
                if !both && !due {
                    return Ok(());
                }
                // Unfinished attempts forfeit.
                for aid in [a1, a2] {
                    if let Some(a) = self.attempts.get_mut(&aid)
                        && !matches!(a.state, AttemptState::Done(_))
                    {
                        a.state = AttemptState::Expired;
                    }
                }
                let pot = stake.times(2)?;
                let result = match (p1, p2) {
                    (None, None) => {
                        for p in [creator, opp] {
                            self.ledger.post(
                                &format!("d{did}:refund:{p}"),
                                &escrow,
                                &Account::Player(p),
                                stake,
                                Kind::Refund,
                                now,
                            )?;
                        }
                        DuelResult {
                            winner: None,
                            points: (None, None),
                            prize: Coins::ZERO,
                            cut: Coins::ZERO,
                            note: "both_forfeited",
                        }
                    }
                    (a, b) => {
                        let tie = a.is_some() && a == b;
                        let (split, winner) = if tie {
                            (split_pool(pot, cut_bp, &[50, 50], 2)?, None)
                        } else {
                            let w = if a.unwrap_or(0) >= b.unwrap_or(0) && a.is_some() {
                                creator
                            } else {
                                opp
                            };
                            (split_pool(pot, cut_bp, &[100], 1)?, Some(w))
                        };
                        if split.cut.0 > 0 {
                            self.ledger.post(
                                &format!("d{did}:cut"),
                                &escrow,
                                &Account::Sink,
                                split.cut,
                                Kind::HouseCut,
                                now,
                            )?;
                        }
                        if split.remainder.0 > 0 {
                            self.ledger.post(
                                &format!("d{did}:rem"),
                                &escrow,
                                &Account::Sink,
                                split.remainder,
                                Kind::Rounding,
                                now,
                            )?;
                        }
                        let receivers: Vec<PlayerId> =
                            winner.map_or_else(|| vec![creator, opp], |w| vec![w]);
                        for (p, prize) in receivers.iter().zip(&split.prizes) {
                            if prize.0 > 0 {
                                self.ledger.post(
                                    &format!("d{did}:prize:{p}"),
                                    &escrow,
                                    &Account::Player(*p),
                                    *prize,
                                    Kind::Prize,
                                    now,
                                )?;
                            }
                        }
                        DuelResult {
                            winner,
                            points: (a, b),
                            prize: split.prizes.first().copied().unwrap_or(Coins::ZERO),
                            cut: split.cut,
                            note: if tie {
                                "tie"
                            } else if both {
                                "played"
                            } else {
                                "opponent_forfeited"
                            },
                        }
                    }
                };
                if let Some(d) = self.duels.get_mut(&did) {
                    d.state = DuelState::Settled;
                    d.result = Some(result);
                }
                Ok(())
            }
        }
    }

    // ---- attempts -----------------------------------------------------------------

    fn seed_of<'a>(&'a self, a: &'a Attempt) -> Result<&'a Seed, Error> {
        match a.source {
            Source::Solo => a.solo_seed.as_ref().ok_or(Error::NotFound("seed")),
            Source::Tournament(t) => self
                .tournaments
                .get(&t)
                .map(|t| &t.seed)
                .ok_or(Error::NotFound("tournament")),
            Source::Duel(d) => self
                .duels
                .get(&d)
                .map(|d| &d.seed)
                .ok_or(Error::NotFound("duel")),
        }
    }

    /// Start a free solo practice attempt.
    ///
    /// # Errors
    /// Rate-limit and entropy errors.
    pub fn solo_start(&mut self, pid: PlayerId, game: Game, now: u64) -> Result<Value, Error> {
        self.guard(pid, now)?;
        let seed = self.seed()?;
        let aid = self.new_attempt(pid, game, Source::Solo, Some(seed));
        self.start_inner(pid, aid, now)
    }

    /// Start (or resume) an attempt: the puzzle is sent and the clock starts.
    ///
    /// # Errors
    /// Ownership, window and state errors.
    pub fn start_attempt(&mut self, pid: PlayerId, aid: u64, now: u64) -> Result<Value, Error> {
        self.guard(pid, now)?;
        self.start_inner(pid, aid, now)
    }

    fn start_inner(&mut self, pid: PlayerId, aid: u64, now: u64) -> Result<Value, Error> {
        let a = self
            .attempts
            .get(&aid)
            .filter(|a| a.player == pid)
            .ok_or(Error::NotFound("attempt"))?;
        let (game, source) = (a.game, a.source);
        let (start_ms, deadline_ms) = match a.state {
            AttemptState::Done(_) | AttemptState::Expired => {
                return Err(Error::WrongState("attempt_finished"));
            }
            AttemptState::Started {
                start_ms,
                deadline_ms,
            } => {
                if now > deadline_ms {
                    if let Some(a) = self.attempts.get_mut(&aid) {
                        a.state = AttemptState::Expired;
                    }
                    return Err(Error::TooLate);
                }
                (start_ms, deadline_ms)
            }
            AttemptState::Pending => {
                let mut deadline = now + game.time_limit_ms() + self.cfg.grace_ms;
                match source {
                    Source::Solo => {}
                    Source::Tournament(t) => {
                        let t = self
                            .tournaments
                            .get(&t)
                            .ok_or(Error::NotFound("tournament"))?;
                        if self.phase(t, now) != Phase::Open {
                            return Err(Error::WindowClosed);
                        }
                    }
                    Source::Duel(d) => {
                        let d = self.duels.get(&d).ok_or(Error::NotFound("duel"))?;
                        if d.state != DuelState::Active || now >= d.expires_ms {
                            return Err(Error::WrongState("duel_not_active"));
                        }
                        deadline = deadline.min(d.expires_ms);
                    }
                }
                if let Some(a) = self.attempts.get_mut(&aid) {
                    a.state = AttemptState::Started {
                        start_ms: now,
                        deadline_ms: deadline,
                    };
                }
                (now, deadline)
            }
        };
        let a = self.attempts.get(&aid).ok_or(Error::NotFound("attempt"))?;
        let seed = self.seed_of(a)?;
        let puzzle = Puzzle::generate(game, seed);
        Ok(json!({
            "attempt_id": aid,
            "game": game,
            "puzzle": puzzle,
            "commit": seed.commit(),
            "start_ms": start_ms,
            "deadline_ms": deadline_ms,
            "server_now_ms": now,
            "limit_ms": game.time_limit_ms(),
            "practice": source == Source::Solo,
        }))
    }

    /// Submit an answer for scoring. Idempotent per `key`.
    ///
    /// # Errors
    /// Ownership, state, timing, plausibility and answer-shape errors.
    pub fn submit(
        &mut self,
        pid: PlayerId,
        aid: u64,
        key: &str,
        answer: &Value,
        now: u64,
    ) -> Result<Value, Error> {
        self.guard(pid, now)?;
        if key.is_empty() || key.len() > 80 {
            return Err(Error::BadRequest("idempotency_key"));
        }
        let a = self
            .attempts
            .get(&aid)
            .filter(|a| a.player == pid)
            .ok_or(Error::NotFound("attempt"))?;
        let (game, source) = (a.game, a.source);
        let (start_ms, deadline_ms) = match &a.state {
            AttemptState::Done(o) => {
                return if o.key == key {
                    Ok(self.submit_view(aid, o, true))
                } else {
                    Err(Error::AlreadySubmitted)
                };
            }
            AttemptState::Pending => return Err(Error::WrongState("not_started")),
            AttemptState::Expired => return Err(Error::TooLate),
            AttemptState::Started {
                start_ms,
                deadline_ms,
            } => (*start_ms, *deadline_ms),
        };
        if now > deadline_ms {
            self.expire(aid);
            return Err(Error::TooLate);
        }
        let elapsed = now.saturating_sub(start_ms);
        if elapsed < game.min_think_ms() {
            return Err(Error::TooFast);
        }
        // The client clock starts when it gets the puzzle, so it cannot have run
        // longer than the server saw (a little slack for scheduling).
        if game == Game::Timing && timing::latest_press_ms(answer) > elapsed + 250 {
            self.expire(aid);
            return Err(Error::Implausible("clock"));
        }
        let puzzle = Puzzle::generate(
            game,
            self.seed_of(self.attempts.get(&aid).ok_or(Error::NotFound("attempt"))?)?,
        );
        let score = match puzzle.score(answer) {
            Ok(s) => s,
            Err(e @ Error::Implausible(_)) => {
                // Burn the attempt: implausible input is treated as cheating.
                self.expire(aid);
                tracing::warn!(player = pid, attempt = aid, reason = %e, "implausible submission");
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        let outcome = Outcome {
            points: score.points,
            submitted_ms: now,
            key: key.to_owned(),
            detail: score.detail,
        };
        let view = self.submit_view(aid, &outcome, false);
        if let Some(a) = self.attempts.get_mut(&aid) {
            a.state = AttemptState::Done(outcome);
        }
        if let Source::Duel(d) = source {
            self.settle_duel_if_due(d, now)?;
        }
        Ok(view)
    }

    fn expire(&mut self, aid: u64) {
        if let Some(a) = self.attempts.get_mut(&aid) {
            a.state = AttemptState::Expired;
        }
    }

    /// Practice results explain themselves immediately. Tournament and duel results
    /// show only the score until settlement, so nobody can leak the answers.
    fn submit_view(&self, aid: u64, o: &Outcome, replayed: bool) -> Value {
        let a = self.attempts.get(&aid);
        let practice = a.is_some_and(|a| a.source == Source::Solo);
        let mut v = json!({ "attempt_id": aid, "points": o.points, "replayed": replayed, "practice": practice });
        if practice && let Some(seed) = a.and_then(|a| a.solo_seed.as_ref()) {
            v["detail"] = o.detail.clone();
            v["reveal"] = json!({ "seed": seed.to_hex(), "commit": seed.commit() });
        }
        v
    }

    /// Current state of one of the player's attempts.
    ///
    /// # Errors
    /// [`Error::NotFound`].
    pub fn attempt_view(&self, pid: PlayerId, aid: u64) -> Result<Value, Error> {
        let a = self
            .attempts
            .get(&aid)
            .filter(|a| a.player == pid)
            .ok_or(Error::NotFound("attempt"))?;
        let points = match &a.state {
            AttemptState::Done(o) => Some(o.points),
            _ => None,
        };
        Ok(json!({ "attempt_id": aid, "game": a.game, "state": a.state.label(), "points": points }))
    }

    // ---- views --------------------------------------------------------------------

    /// The player's own summary.
    ///
    /// # Errors
    /// [`Error::NotFound`] for an unknown player.
    pub fn me(&self, pid: PlayerId, now: u64) -> Result<Value, Error> {
        let p = self.players.get(&pid).ok_or(Error::NotFound("player"))?;
        Ok(json!({
            "id": pid,
            "name": p.name,
            "token": p.token,
            "balance_cc": self.balance(pid),
            "daily_loss_cc": self.ledger.daily_net_loss(pid, now),
            "daily_loss_cap_cc": self.cfg.daily_loss_cap,
            "min_stake_cc": self.cfg.min_stake,
            "max_stake_cc": self.cfg.max_stake,
            "cut_bp": self.cfg.cut_bp,
            "circulating_cc": self.ledger.circulating(),
            "sunk_cc": self.ledger.sunk(),
            "ledger_checksum": self.ledger.checksum(),
            "now_ms": now,
        }))
    }

    fn my_attempt_in(&self, pid: PlayerId, source: Source) -> Option<(u64, &'static str)> {
        self.attempts
            .iter()
            .find(|(_, a)| a.player == pid && a.source == source)
            .map(|(id, a)| (*id, a.state.label()))
    }

    fn tournament_json(&self, pid: PlayerId, tid: u64, t: &Tournament, now: u64) -> Value {
        let phase = self.phase(t, now);
        let n = t.entries.len();
        let pool = t
            .fee
            .times(i64::try_from(n).unwrap_or(0))
            .unwrap_or(Coins::ZERO);
        let preview = split_pool(
            pool,
            t.cut_bp,
            &self.cfg.weights,
            n.min(self.cfg.weights.len()),
        )
        .ok();
        let mine = self.my_attempt_in(pid, Source::Tournament(tid));
        let mut v = json!({
            "id": tid,
            "game": t.game,
            "fee_cc": t.fee,
            "cut_bp": t.cut_bp,
            "phase": match phase { Phase::Open => "open", Phase::Closing => "closing", Phase::Settled => "settled", Phase::Cancelled => "cancelled" },
            "closes_ms": t.closes_ms,
            "settle_ms": t.settle_ms,
            "now_ms": now,
            "players": n,
            "min_players": self.cfg.min_players,
            "pool_cc": pool,
            "preview": preview.map(|s| json!({ "cut_cc": s.cut, "prizes_cc": s.prizes })),
            "commit": t.commit,
            "entered": mine.is_some(),
            "my_attempt": mine.map(|m| m.0),
            "my_state": mine.map(|m| m.1),
        });
        if let Some(r) = &t.done {
            v["result"] = json!({
                "cancelled": r.cancelled,
                "cut_cc": r.cut,
                "rounding_cc": r.remainder,
                "seed": t.seed.to_hex(),
                "commit_ok": verify_reveal(&t.commit, &t.seed.to_hex()),
                "standings": r.standings.iter().map(|s| json!({
                    "rank": s.rank, "name": self.name(s.player), "points": s.points,
                    "prize_cc": s.prize, "you": s.player == pid,
                })).collect::<Vec<_>>(),
            });
        }
        v
    }

    /// One tournament in full.
    ///
    /// # Errors
    /// [`Error::NotFound`].
    pub fn tournament_view(&self, pid: PlayerId, tid: u64, now: u64) -> Result<Value, Error> {
        let t = self
            .tournaments
            .get(&tid)
            .ok_or(Error::NotFound("tournament"))?;
        Ok(self.tournament_json(pid, tid, t, now))
    }

    fn duel_json(&self, pid: PlayerId, did: u64, d: &Duel, now: u64) -> Value {
        let mine_attempt = if d.creator == pid {
            Some(d.attempts.0)
        } else if d.opponent == Some(pid) {
            d.attempts.1
        } else {
            None
        };
        let my_state = mine_attempt
            .and_then(|a| self.attempts.get(&a))
            .map(|a| a.state.label());
        let state = match d.state {
            DuelState::Open => "open",
            DuelState::Active => "active",
            DuelState::Settled => "settled",
            DuelState::Cancelled => "cancelled",
        };
        let mut v = json!({
            "id": did,
            "game": d.game,
            "stake_cc": d.stake,
            "pot_cc": d.stake.times(2).unwrap_or(Coins::ZERO),
            "cut_bp": self.cfg.cut_bp,
            "state": state,
            "creator": self.name(d.creator),
            "opponent": d.opponent.map(|o| self.name(o)),
            "mine": mine_attempt.is_some(),
            "i_created": d.creator == pid,
            "my_attempt": mine_attempt,
            "my_state": my_state,
            "expires_ms": d.expires_ms,
            "commit": d.commit,
            "now_ms": now,
        });
        if let Some(r) = &d.result {
            v["result"] = json!({
                "note": r.note,
                "winner": r.winner.map(|w| self.name(w)),
                "you_won": r.winner == Some(pid),
                "points": { "creator": r.points.0, "opponent": r.points.1 },
                "prize_cc": r.prize,
                "cut_cc": r.cut,
                "seed": d.seed.to_hex(),
                "commit_ok": verify_reveal(&d.commit, &d.seed.to_hex()),
            });
        }
        v
    }

    /// The hall: open tournaments, recent results, duels.
    #[must_use]
    pub fn lobby(&self, pid: PlayerId, now: u64) -> Value {
        let mut live = Vec::new();
        let mut recent = Vec::new();
        for (id, t) in self.tournaments.iter().rev() {
            let j = self.tournament_json(pid, *id, t, now);
            match self.phase(t, now) {
                Phase::Open | Phase::Closing => live.push(j),
                // Windows nobody entered are not worth listing.
                _ if recent.len() < 6 && !t.entries.is_empty() => recent.push(j),
                _ => {}
            }
        }
        live.sort_by_key(|j| (j["game"].as_str().map(str::to_owned), j["fee_cc"].as_i64()));
        let mut open_duels = Vec::new();
        let mut my_duels = Vec::new();
        for (id, d) in self.duels.iter().rev() {
            let j = self.duel_json(pid, *id, d, now);
            if j["mine"] == json!(true) {
                if my_duels.len() < 8 {
                    my_duels.push(j);
                }
            } else if d.state == DuelState::Open && now < d.expires_ms {
                open_duels.push(j);
            }
        }
        json!({
            "now_ms": now,
            "tournaments": live,
            "recent_tournaments": recent,
            "open_duels": open_duels,
            "my_duels": my_duels,
        })
    }

    /// The player's recent ledger postings.
    #[must_use]
    pub fn ledger_view(&self, pid: PlayerId) -> Value {
        let me = Account::Player(pid);
        let rows: Vec<Value> = self
            .ledger
            .player_postings(pid)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .take(40)
            .map(|p| {
                let sign = if p.to == me { 1 } else { -1 };
                json!({ "seq": p.seq, "kind": p.kind, "amount_cc": p.amount.0 * sign, "at_ms": p.at_ms, "key": p.key })
            })
            .collect();
        json!({ "postings": rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::dash::STOPS;

    const T0: u64 = 1_000_000;

    fn engine() -> Engine {
        let mut n = 0u8;
        let seeder: Seeder = Box::new(move || {
            n = n.wrapping_add(1);
            Ok(Seed::from_bytes([n; 32]))
        });
        let mut e = Engine::new(Config::default(), seeder);
        e.tick(T0).unwrap();
        e
    }

    fn tournament(e: &Engine, game: Game, fee: i64) -> u64 {
        *e.tournaments
            .iter()
            .find(|(_, t)| t.game == game && t.fee == Coins::whole(fee) && t.done.is_none())
            .map(|(id, _)| id)
            .unwrap()
    }

    fn dash_order(scrambled: bool) -> Value {
        let mut order: Vec<usize> = (0..STOPS).collect();
        if scrambled {
            // A deliberately different tour (a reversed one would tie: same closed length).
            order = vec![0, 2, 4, 6, 1, 3, 5];
        }
        json!({ "order": order })
    }

    /// Enter, start and submit one dash attempt; returns the attempt id.
    fn play(e: &mut Engine, p: PlayerId, tid: u64, rev: bool, at: u64) -> u64 {
        let aid = e.enter_tournament(p, tid, &format!("k{p}"), at).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        e.start_attempt(p, aid, at).unwrap();
        e.submit(p, aid, &format!("s{p}"), &dash_order(rev), at + 5_000)
            .unwrap();
        aid
    }

    #[test]
    fn tournament_pays_pool_minus_cut_and_creates_no_coins() {
        let mut e = engine();
        let ps: Vec<PlayerId> = (0..3).map(|_| e.new_player(T0).unwrap()).collect();
        let before = e.ledger.circulating();
        assert_eq!(before, Coins::whole(3_000));
        let tid = tournament(&e, Game::Dash, 100);
        for (i, p) in ps.iter().enumerate() {
            play(&mut e, *p, tid, i % 2 == 1, T0 + 1_000 * (i as u64 + 1));
        }
        assert_eq!(
            e.ledger.balance(&Account::Escrow(format!("t{tid}"))),
            Coins::whole(300)
        );
        let settle = e.tournaments[&tid].settle_ms;
        e.tick(settle).unwrap();
        let res = e.tournaments[&tid].done.as_ref().unwrap();
        assert!(res.cancelled.is_none());
        // Pool 300, 10 % cut = 30 sunk, the rest is paid out.
        let paid: i64 = res.standings.iter().map(|s| s.prize.0).sum();
        assert_eq!(res.cut, Coins::whole(30));
        assert_eq!(paid + res.cut.0 + res.remainder.0, Coins::whole(300).0);
        assert_eq!(
            e.ledger.balance(&Account::Escrow(format!("t{tid}"))),
            Coins::ZERO
        );
        assert_eq!(
            e.ledger.circulating().0,
            before.0 - res.cut.0 - res.remainder.0
        );
        assert_eq!(e.ledger.sunk().0, res.cut.0 + res.remainder.0);
        assert_eq!(e.ledger.checksum(), 0);
        // Standings are ordered by score.
        assert!(res.standings.windows(2).all(|w| w[0].points >= w[1].points));
    }

    #[test]
    fn too_few_players_refunds_everyone_without_a_cut() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let b = e.new_player(T0).unwrap();
        let tid = tournament(&e, Game::Dash, 20);
        play(&mut e, a, tid, false, T0);
        play(&mut e, b, tid, false, T0);
        e.tick(e.tournaments[&tid].settle_ms).unwrap();
        assert_eq!(
            e.tournaments[&tid].done.as_ref().unwrap().cancelled,
            Some("not_enough_players")
        );
        assert_eq!(e.balance(a), Coins::whole(1_000));
        assert_eq!(e.balance(b), Coins::whole(1_000));
        assert_eq!(e.ledger.sunk(), Coins::ZERO);
    }

    #[test]
    fn duplicate_entry_and_duplicate_submission_are_rejected() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let tid = tournament(&e, Game::Dash, 20);
        let aid = e.enter_tournament(a, tid, "k1", T0).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        // Same key: replay, no second charge. New key: second entry, rejected.
        assert!(
            e.enter_tournament(a, tid, "k1", T0).unwrap()["replayed"]
                .as_bool()
                .unwrap()
        );
        assert!(matches!(
            e.enter_tournament(a, tid, "k2", T0),
            Err(Error::AlreadyEntered)
        ));
        assert_eq!(e.balance(a), Coins::whole(980));
        e.start_attempt(a, aid, T0).unwrap();
        let first = e
            .submit(a, aid, "s1", &dash_order(false), T0 + 5_000)
            .unwrap();
        let replay = e
            .submit(a, aid, "s1", &dash_order(true), T0 + 6_000)
            .unwrap();
        assert_eq!(first["points"], replay["points"]);
        assert!(matches!(
            e.submit(a, aid, "s2", &dash_order(true), T0 + 7_000),
            Err(Error::AlreadySubmitted)
        ));
    }

    #[test]
    fn implausible_timing_is_rejected_and_burns_the_attempt() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let aid = e.solo_start(a, Game::Timing, T0).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        let bad = json!({ "presses_ms": [50, null, null, null, null] });
        let r = e.submit(a, aid, "s", &bad, T0 + timing::TOTAL_MS);
        assert!(matches!(r, Err(Error::Implausible("reaction_too_fast"))));
        let again = e.submit(
            a,
            aid,
            "s2",
            &json!({ "presses_ms": [null,null,null,null,null] }),
            T0 + timing::TOTAL_MS,
        );
        assert!(matches!(again, Err(Error::TooLate)));
    }

    #[test]
    fn claimed_press_times_beyond_the_server_clock_are_rejected() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let aid = e.solo_start(a, Game::Timing, T0).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        // Submitted after 28.6 s but claims a press at 29.9 s.
        let lie = json!({ "presses_ms": [null, null, null, null, 29_900] });
        let r = e.submit(a, aid, "s", &lie, T0 + 28_600);
        assert!(matches!(r, Err(Error::Implausible("clock"))));
    }

    #[test]
    fn instant_solutions_and_late_submissions_are_rejected() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let aid = e.solo_start(a, Game::Dash, T0).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        assert!(matches!(
            e.submit(a, aid, "s", &dash_order(false), T0 + 500),
            Err(Error::TooFast)
        ));
        let late = T0 + Game::Dash.time_limit_ms() + e.cfg.grace_ms + 1;
        assert!(matches!(
            e.submit(a, aid, "s", &dash_order(false), late),
            Err(Error::TooLate)
        ));
    }

    #[test]
    fn commit_is_public_early_and_seed_revealed_only_after_settlement() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let tid = tournament(&e, Game::Price, 20);
        let early = e.tournament_view(a, tid, T0).unwrap();
        assert!(early["commit"].as_str().unwrap().len() == 64);
        assert!(early.get("result").is_none());
        assert!(
            !early
                .to_string()
                .contains(&e.tournaments[&tid].seed.to_hex())
        );
        e.tick(e.tournaments[&tid].settle_ms).unwrap();
        let late = e.tournament_view(a, tid, T0).unwrap();
        assert_eq!(late["result"]["commit_ok"], json!(true));
        assert_eq!(
            late["result"]["seed"],
            json!(e.tournaments[&tid].seed.to_hex())
        );
    }

    #[test]
    fn stake_and_daily_loss_caps() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let r = e.create_duel(a, Game::Dash, Coins::whole(101), "k", T0);
        assert!(matches!(r, Err(Error::StakeTooHigh)));
        let r = e.create_duel(a, Game::Dash, Coins::whole(1), "k", T0);
        assert!(matches!(r, Err(Error::StakeTooLow)));
        for i in 0..3 {
            e.create_duel(a, Game::Dash, Coins::whole(100), &format!("k{i}"), T0)
                .unwrap();
        }
        // 300 coins already at risk today: the cap is reached.
        let r = e.create_duel(a, Game::Dash, Coins::whole(5), "k9", T0);
        assert!(matches!(
            r,
            Err(Error::DailyLossCap) | Err(Error::WrongState(_))
        ));
        let tid = tournament(&e, Game::Dash, 20);
        assert!(matches!(
            e.enter_tournament(a, tid, "x", T0),
            Err(Error::DailyLossCap)
        ));
    }

    fn finish_duel(e: &mut Engine, a: PlayerId, b: PlayerId, at: u64) -> u64 {
        let d = e
            .create_duel(a, Game::Dash, Coins::whole(50), &format!("c{at}"), at)
            .unwrap();
        let did = d["duel_id"].as_u64().unwrap();
        let aa = d["attempt_id"].as_u64().unwrap();
        let ba = e.accept_duel(b, did, &format!("a{at}"), at).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        for (p, aid, rev) in [(a, aa, false), (b, ba, true)] {
            e.start_attempt(p, aid, at).unwrap();
            e.submit(p, aid, "s", &dash_order(rev), at + 5_000).unwrap();
        }
        did
    }

    #[test]
    fn duel_pays_winner_pot_minus_cut_and_conserves_coins() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let b = e.new_player(T0).unwrap();
        let did = finish_duel(&mut e, a, b, T0);
        let d = &e.duels[&did];
        assert_eq!(d.state, DuelState::Settled);
        let r = d.result.as_ref().unwrap();
        assert!(r.winner.is_some(), "the two tours differ in length");
        assert_eq!(
            r.prize.0 + r.cut.0 + e.ledger.balance(&Account::Escrow(format!("d{did}"))).0,
            Coins::whole(100).0
        );
        assert_eq!(
            e.ledger.circulating().0 + e.ledger.sunk().0,
            Coins::whole(2_000).0
        );
        assert_eq!(
            e.balance(a).0 + e.balance(b).0,
            Coins::whole(2_000).0 - r.cut.0
        );
        assert_eq!(e.ledger.checksum(), 0);
    }

    #[test]
    fn tied_duel_splits_the_pot_minus_cut() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let b = e.new_player(T0).unwrap();
        let d = e
            .create_duel(a, Game::Dash, Coins::whole(50), "c", T0)
            .unwrap();
        let did = d["duel_id"].as_u64().unwrap();
        let aa = d["attempt_id"].as_u64().unwrap();
        let ba = e.accept_duel(b, did, "a", T0).unwrap()["attempt_id"]
            .as_u64()
            .unwrap();
        for (p, aid) in [(a, aa), (b, ba)] {
            e.start_attempt(p, aid, T0).unwrap();
            e.submit(p, aid, "s", &dash_order(false), T0 + 5_000)
                .unwrap();
        }
        assert!(e.duels[&did].result.as_ref().unwrap().winner.is_none());
        assert_eq!(e.balance(a), Coins::whole(995));
        assert_eq!(e.balance(b), Coins::whole(995));
        assert_eq!(e.ledger.sunk(), Coins::whole(10));
    }

    #[test]
    fn same_pair_cannot_duel_repeatedly_and_self_duel_is_rejected() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let b = e.new_player(T0).unwrap();
        let c = e.new_player(T0).unwrap();
        finish_duel(&mut e, a, b, T0);
        let d = e
            .create_duel(a, Game::Dash, Coins::whole(10), "again", T0 + 60_000)
            .unwrap();
        let did = d["duel_id"].as_u64().unwrap();
        assert!(matches!(
            e.accept_duel(b, did, "x", T0 + 61_000),
            Err(Error::PairLimit)
        ));
        assert!(matches!(
            e.accept_duel(a, did, "x", T0 + 61_000),
            Err(Error::SelfDuel)
        ));
        // A third account is fine, and so is the same pair a day later.
        assert!(e.accept_duel(c, did, "x", T0 + 62_000).is_ok());
        let d2 = e
            .create_duel(a, Game::Dash, Coins::whole(10), "later", T0 + DAY_MS + 5)
            .unwrap();
        assert!(
            e.accept_duel(b, d2["duel_id"].as_u64().unwrap(), "y", T0 + DAY_MS + 6)
                .is_ok()
        );
    }

    #[test]
    fn unaccepted_duel_expires_with_a_full_refund() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        e.create_duel(a, Game::Price, Coins::whole(40), "k", T0)
            .unwrap();
        assert_eq!(e.balance(a), Coins::whole(960));
        e.tick(T0 + e.cfg.duel_open_ttl_ms).unwrap();
        assert_eq!(e.balance(a), Coins::whole(1_000));
        assert_eq!(e.ledger.sunk(), Coins::ZERO);
    }

    #[test]
    fn rate_limit_kicks_in() {
        let mut e = engine();
        let a = e.new_player(T0).unwrap();
        let mut limited = false;
        for _ in 0..200 {
            if matches!(e.solo_start(a, Game::Dash, T0), Err(Error::RateLimited)) {
                limited = true;
                break;
            }
        }
        assert!(limited);
    }
}
