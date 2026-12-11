//! Council elections, proposals, and inactivity for one city-hour.
//!
//! Membership is refreshed every hour. Election phases advance at local
//! hour 00, using the dates stored on the election. A proposal closes in
//! the hour that passes its `closes_at`.

mod rules {
    use std::collections::BTreeMap;

    use chrono::{DateTime, Datelike, LocalResult, NaiveDate, TimeZone, Utc};
    use chrono_tz::Tz;
    use terra_core::config::{DefaultTaxes, ElectionRules, Levers};
    use terra_core::config_watch::CityLevers;
    use terra_core::domain::ElectionPhase;

    /// Local dates of one election. `closes` is the country's election day.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct ElectionSchedule {
        pub(super) notice: NaiveDate,
        pub(super) candidacy: NaiveDate,
        pub(super) voting: NaiveDate,
        pub(super) closes: NaiveDate,
    }

    /// Dates for `country` in `year`, or the `default` calendar entry.
    ///
    /// The calendar lives in `terra_core::economy::civic::election_dates_for`
    /// (plan 14: the calendar date is the day voting closes); this only
    /// renames its fields.
    #[must_use]
    pub(super) fn schedule(
        country: &str,
        year: i32,
        rules: &ElectionRules,
    ) -> Option<ElectionSchedule> {
        let dates = terra_core::economy::civic::election_dates_for(country, year, rules).ok()?;
        Some(ElectionSchedule {
            notice: dates.notice_start,
            candidacy: dates.candidacy_start,
            voting: dates.voting_start,
            closes: dates.election_day,
        })
    }

    /// Year whose election is in progress on `today`, including its close date.
    ///
    /// After that close, and before the next notice date, there is no active year.
    #[must_use]
    pub(super) fn active_year(
        today: NaiveDate,
        country: &str,
        rules: &ElectionRules,
    ) -> Option<i32> {
        let year = today.year();
        let this_year = schedule(country, year, rules)?;
        if today >= this_year.notice {
            return Some(year);
        }
        let previous = schedule(country, year.checked_sub(1)?, rules)?;
        if today <= previous.closes {
            return Some(year - 1);
        }
        None
    }

    /// Phase whose window contains `today`.
    ///
    /// The close date itself is [`ElectionPhase::Closed`]. Days before notice
    /// are not in an election yet.
    #[must_use]
    pub(super) fn phase_on(schedule: ElectionSchedule, today: NaiveDate) -> Option<ElectionPhase> {
        if today < schedule.notice {
            None
        } else if today < schedule.candidacy {
            Some(ElectionPhase::Notice)
        } else if today < schedule.voting {
            Some(ElectionPhase::Candidacy)
        } else if today < schedule.closes {
            Some(ElectionPhase::Voting)
        } else {
            Some(ElectionPhase::Closed)
        }
    }

    /// `0` for notice through `3` for closed.
    #[must_use]
    pub(super) const fn phase_ord(phase: ElectionPhase) -> u8 {
        match phase {
            ElectionPhase::Notice => 0,
            ElectionPhase::Candidacy => 1,
            ElectionPhase::Voting => 2,
            ElectionPhase::Closed => 3,
        }
    }

    /// Local midnight of `date` in `tz_name`, as UTC.
    ///
    /// An ambiguous midnight (a DST fold) uses the earlier offset.
    #[must_use]
    pub(super) fn local_midnight(date: NaiveDate, tz_name: &str) -> Option<DateTime<Utc>> {
        let tz: Tz = tz_name.parse().ok()?;
        let naive = date.and_hms_opt(0, 0, 0)?;
        let local = match tz.from_local_datetime(&naive) {
            LocalResult::Single(dt) | LocalResult::Ambiguous(dt, _) => dt,
            LocalResult::None => return None,
        };
        Some(local.with_timezone(&Utc))
    }

    /// Calendar date of `ts` in `tz_name`.
    #[must_use]
    pub(super) fn local_date(ts: DateTime<Utc>, tz_name: &str) -> Option<NaiveDate> {
        let tz: Tz = tz_name.parse().ok()?;
        Some(ts.with_timezone(&tz).date_naive())
    }

    /// Yes votes divided by council size must be greater than `pass_ratio`.
    ///
    /// A council of size 0 cannot pass anything. Non-voters are the gap
    /// between `yes` and `council_size`, so they count as no.
    #[must_use]
    pub(super) fn proposal_passes(yes: i64, council_size: i64, pass_ratio: f64) -> bool {
        if council_size <= 0 || yes <= 0 || !pass_ratio.is_finite() {
            return false;
        }
        #[allow(clippy::cast_precision_loss)]
        let (yes_f, size_f) = (yes as f64, council_size as f64);
        yes_f / size_f > pass_ratio
    }

    /// `missed` has reached `limit`.
    #[must_use]
    pub(super) fn missed_enough(missed: i16, limit: u32) -> bool {
        u32::try_from(missed).is_ok_and(|count| count >= limit)
    }

    /// NPC levers: config tax defaults, default inactivity, equal budget shares.
    #[must_use]
    pub(super) fn npc_levers(taxes: &DefaultTaxes, levers: &Levers) -> CityLevers {
        CityLevers {
            property_tax_rate: taxes.property_rate_per_year,
            sales_tax_rate: taxes.sales_rate,
            zoning: BTreeMap::new(),
            inactivity_n: levers.inactivity_n.default,
            budget: default_budget(&levers.budget.items, levers.budget.sum),
        }
    }

    /// Equal shares of `sum`. The last item absorbs the rounding remainder.
    #[must_use]
    pub(super) fn default_budget(items: &[String], sum: f64) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        let Ok(count) = u16::try_from(items.len()) else {
            return out;
        };
        if count == 0 || !sum.is_finite() {
            return out;
        }
        let share = sum / f64::from(count);
        let mut running = 0.0;
        for (index, item) in items.iter().enumerate() {
            let last = index + 1 == items.len();
            let value = if last { sum - running } else { share };
            running += value;
            out.insert(item.clone(), value);
        }
        out
    }
}

mod model {
    use std::collections::BTreeMap;

    use chrono::{DateTime, Datelike, NaiveDate, Utc};
    use serde_json::Value;
    use terra_core::config::ElectionRules;
    use terra_core::config_watch::CityLevers;
    use terra_core::domain::{AccountId, CityId, ElectionId, ElectionPhase, Lever, ProposalId};
    use uuid::Uuid;

    use super::rules::{self, ElectionSchedule};

    /// One councillor.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Seat {
        pub(super) account: AccountId,
        pub(super) since: DateTime<Utc>,
        pub(super) missed: i16,
    }

    /// A candidate and the votes already cast for them.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Candidate {
        pub(super) account: AccountId,
        pub(super) votes: i64,
        pub(super) at: DateTime<Utc>,
    }

    /// An election the stage may advance. Dates are local calendar days.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Election {
        pub(super) id: ElectionId,
        pub(super) year: i32,
        pub(super) phase: ElectionPhase,
        pub(super) notice: NaiveDate,
        pub(super) candidacy: NaiveDate,
        pub(super) voting: NaiveDate,
        pub(super) closes: NaiveDate,
        pub(super) candidates: Vec<Candidate>,
    }

    impl Election {
        fn schedule(&self) -> ElectionSchedule {
            ElectionSchedule {
                notice: self.notice,
                candidacy: self.candidacy,
                voting: self.voting,
                closes: self.closes,
            }
        }
    }

    /// A proposal that may close in this hour.
    #[derive(Debug, Clone, PartialEq)]
    pub(super) struct Proposal {
        pub(super) id: ProposalId,
        pub(super) lever: Lever,
        pub(super) value: Value,
        pub(super) open: bool,
        pub(super) closes_at: DateTime<Utc>,
        /// Accounts that have voted, yes or no.
        pub(super) voters: Vec<AccountId>,
        pub(super) yes: i64,
    }

    /// Civic state the stage reads and then replaces through [`effects`].
    #[derive(Debug, Clone, PartialEq)]
    pub(super) struct World {
        pub(super) city: CityId,
        pub(super) country: String,
        pub(super) members: Vec<AccountId>,
        pub(super) council: Vec<Seat>,
        /// Winners of the last closed election, in rank order.
        ///
        /// Runner-ups are the rest of [`Self::ranking`]. The schema does not
        /// store this slate, so the loader approximates it as the top
        /// `council_size` candidates.
        pub(super) elected: Vec<AccountId>,
        pub(super) ranking: Vec<AccountId>,
        pub(super) npc: bool,
        pub(super) levers: CityLevers,
        pub(super) election: Option<Election>,
        pub(super) proposals: Vec<Proposal>,
        pub(super) kv_version: u64,
    }

    /// What the hour does to the city. [`apply`] is the meaning of each one.
    #[derive(Debug, Clone, PartialEq)]
    pub(super) enum Effect {
        MarkActive,
        OpenElection {
            id: ElectionId,
            year: i32,
            notice: NaiveDate,
            candidacy: NaiveDate,
            voting: NaiveDate,
            closes: NaiveDate,
        },
        SetPhase {
            id: ElectionId,
            phase: ElectionPhase,
        },
        /// Seat `winners` and remember `ranking` (best first) for vacancies.
        CloseElection {
            id: ElectionId,
            winners: Vec<AccountId>,
            ranking: Vec<AccountId>,
        },
        SetNpc {
            levers: CityLevers,
        },
        CloseProposal {
            id: ProposalId,
            passed: bool,
        },
        SetLevers {
            levers: CityLevers,
        },
        ResetMissed {
            account: AccountId,
        },
        IncMissed {
            account: AccountId,
        },
        RemoveCouncillor {
            account: AccountId,
        },
        SeatRunner {
            account: AccountId,
        },
        Notify {
            account: AccountId,
            kind: &'static str,
            payload: Value,
        },
        CityEvent {
            kind: &'static str,
            proposal_id: Option<ProposalId>,
            data: Value,
        },
    }

    /// Tunables for one city-hour. `seats` is the formula result.
    pub(super) struct Rules<'a> {
        pub(super) election: &'a ElectionRules,
        pub(super) pass_ratio: f64,
        pub(super) min_members: u32,
        pub(super) seats: u32,
        pub(super) defaults: &'a CityLevers,
        /// Bounds used by `economy::civic::validate_lever` when a proposal closes.
        pub(super) bundle: &'a terra_core::config::Bundle,
    }

    /// The clock the stage is pretending to run at.
    #[derive(Debug, Clone, Copy)]
    pub(super) struct When {
        pub(super) now: DateTime<Utc>,
        pub(super) local_date: NaiveDate,
        pub(super) local_hour: u8,
        /// First hour of the local date: the hour that advances elections.
        pub(super) daily: bool,
    }

    /// Effects of this hour, in the order they must be applied.
    pub(super) fn effects<F>(
        world: &World,
        when: &When,
        rules: &Rules<'_>,
        ids: &mut F,
    ) -> Vec<Effect>
    where
        F: FnMut() -> Uuid,
    {
        let mut sim = world.clone();
        let mut out = Vec::new();
        if !world.members.is_empty() {
            out.push(Effect::MarkActive);
        }
        let mut closed_election = false;
        if when.daily {
            let step = election_step(&sim, when, rules, ids);
            closed_election = step.iter().any(closes_election);
            apply_all(&mut sim, &step, when.now);
            out.extend(step);
        }
        let step = proposal_step(&sim, when, rules, closed_election);
        apply_all(&mut sim, &step, when.now);
        out.extend(step);
        let step = inactivity_step(&sim, rules);
        out.extend(step);
        out
    }

    /// Applies `effects` to `world`. Notifications are not stored on [`World`].
    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(super) fn apply(world: &mut World, effects: &[Effect], now: DateTime<Utc>) {
        apply_all(world, effects, now);
    }

    fn apply_all(world: &mut World, effects: &[Effect], now: DateTime<Utc>) {
        for effect in effects {
            apply_one(world, effect, now);
        }
    }

    fn apply_one(world: &mut World, effect: &Effect, now: DateTime<Utc>) {
        match effect {
            Effect::MarkActive
            | Effect::Notify { .. }
            | Effect::CityEvent { .. }
            | Effect::ResetMissed { .. }
            | Effect::IncMissed { .. }
            | Effect::RemoveCouncillor { .. }
            | Effect::SeatRunner { .. } => apply_people(world, effect, now),
            Effect::OpenElection { .. }
            | Effect::SetPhase { .. }
            | Effect::CloseElection { .. }
            | Effect::CloseProposal { .. }
            | Effect::SetNpc { .. }
            | Effect::SetLevers { .. } => apply_records(world, effect, now),
        }
    }

    fn apply_people(world: &mut World, effect: &Effect, now: DateTime<Utc>) {
        match effect {
            Effect::ResetMissed { account } => {
                if let Some(seat) = seat_mut(world, *account) {
                    seat.missed = 0;
                }
            }
            Effect::IncMissed { account } => {
                if let Some(seat) = seat_mut(world, *account) {
                    seat.missed = seat.missed.saturating_add(1);
                }
            }
            Effect::RemoveCouncillor { account } => {
                world.council.retain(|seat| seat.account != *account);
            }
            Effect::SeatRunner { account } => {
                world.council.push(Seat {
                    account: *account,
                    since: now,
                    missed: 0,
                });
            }
            _ => {}
        }
    }

    fn apply_records(world: &mut World, effect: &Effect, now: DateTime<Utc>) {
        match effect {
            Effect::OpenElection {
                id,
                year,
                notice,
                candidacy,
                voting,
                closes,
            } => {
                world.election = Some(Election {
                    id: *id,
                    year: *year,
                    phase: ElectionPhase::Notice,
                    notice: *notice,
                    candidacy: *candidacy,
                    voting: *voting,
                    closes: *closes,
                    candidates: Vec::new(),
                });
            }
            Effect::SetPhase { id, phase } => {
                if let Some(election) = election_mut(world, *id) {
                    election.phase = *phase;
                }
            }
            Effect::CloseElection {
                id,
                winners,
                ranking,
            } => {
                if let Some(election) = election_mut(world, *id) {
                    election.phase = ElectionPhase::Closed;
                }
                world.council = winners
                    .iter()
                    .copied()
                    .map(|account| Seat {
                        account,
                        since: now,
                        missed: 0,
                    })
                    .collect();
                world.elected.clone_from(winners);
                world.ranking.clone_from(ranking);
                world.npc = false;
            }
            Effect::CloseProposal { id, passed } => {
                if let Some(proposal) = world.proposals.iter_mut().find(|row| row.id == *id) {
                    proposal.open = false;
                    let _ = passed;
                }
            }
            Effect::SetNpc { levers } => {
                world.npc = true;
                world.levers.clone_from(levers);
                world.council.clear();
                world.kv_version = world.kv_version.saturating_add(1);
            }
            Effect::SetLevers { levers } => {
                world.levers.clone_from(levers);
                world.kv_version = world.kv_version.saturating_add(1);
            }
            _ => {}
        }
    }

    fn election_step<F>(world: &World, when: &When, rules: &Rules<'_>, ids: &mut F) -> Vec<Effect>
    where
        F: FnMut() -> Uuid,
    {
        if member_count(world) < rules.min_members {
            return below_minimum(world, rules);
        }
        if let Some(election) = &world.election {
            return advance_election(world, election, when, rules);
        }
        open_if_notice(world, when, rules, ids)
    }

    fn below_minimum(world: &World, rules: &Rules<'_>) -> Vec<Effect> {
        let mut out = Vec::new();
        if let Some(election) = &world.election
            && election.phase != ElectionPhase::Closed
        {
            out.push(Effect::SetPhase {
                id: election.id,
                phase: ElectionPhase::Closed,
            });
        }
        if !world.npc || !world.council.is_empty() {
            out.push(Effect::SetNpc {
                levers: rules.defaults.clone(),
            });
        }
        out
    }

    fn advance_election(
        world: &World,
        election: &Election,
        when: &When,
        rules: &Rules<'_>,
    ) -> Vec<Effect> {
        if election.phase == ElectionPhase::Closed {
            return Vec::new();
        }
        let Some(target) = rules::phase_on(election.schedule(), when.local_date) else {
            return Vec::new();
        };
        if rules::phase_ord(target) <= rules::phase_ord(election.phase) {
            return Vec::new();
        }
        if target == ElectionPhase::Closed {
            return close_election(world, election, rules);
        }
        vec![Effect::SetPhase {
            id: election.id,
            phase: target,
        }]
    }

    fn close_election(world: &World, election: &Election, rules: &Rules<'_>) -> Vec<Effect> {
        let ranked = rank(&election.candidates);
        let seats = usize::try_from(rules.seats).unwrap_or(usize::MAX);
        let winners: Vec<AccountId> = ranked.iter().copied().take(seats).collect();
        let min = usize::try_from(rules.min_members).unwrap_or(usize::MAX);
        if winners.len() < min {
            let mut out = vec![Effect::SetPhase {
                id: election.id,
                phase: ElectionPhase::Closed,
            }];
            if !world.npc || !world.council.is_empty() {
                out.push(Effect::SetNpc {
                    levers: rules.defaults.clone(),
                });
            }
            out.extend(member_notices(world, election.id, ElectionPhase::Closed));
            return out;
        }
        let mut out = vec![Effect::CloseElection {
            id: election.id,
            winners: winners.clone(),
            ranking: ranked,
        }];
        out.extend(member_notices(world, election.id, ElectionPhase::Closed));
        out.push(Effect::CityEvent {
            kind: "election_result",
            proposal_id: None,
            data: serde_json::json!({
                "election_id": election.id,
                "council": winners,
            }),
        });
        out
    }

    fn open_if_notice<F>(world: &World, when: &When, rules: &Rules<'_>, ids: &mut F) -> Vec<Effect>
    where
        F: FnMut() -> Uuid,
    {
        let Some(year) = rules::active_year(when.local_date, &world.country, rules.election) else {
            return Vec::new();
        };
        let Some(schedule) = rules::schedule(&world.country, year, rules.election) else {
            return Vec::new();
        };
        if when.local_date != schedule.notice {
            return Vec::new();
        }
        let id = ElectionId::from_uuid(ids());
        let mut out = vec![Effect::OpenElection {
            id,
            year: schedule.closes.year(),
            notice: schedule.notice,
            candidacy: schedule.candidacy,
            voting: schedule.voting,
            closes: schedule.closes,
        }];
        out.extend(member_notices(world, id, ElectionPhase::Notice));
        out
    }

    fn proposal_step(
        world: &World,
        when: &When,
        rules: &Rules<'_>,
        skip_misses: bool,
    ) -> Vec<Effect> {
        let mut due: Vec<&Proposal> = world
            .proposals
            .iter()
            .filter(|proposal| proposal.open && proposal.closes_at <= when.now)
            .collect();
        due.sort_by(|left, right| {
            left.closes_at
                .cmp(&right.closes_at)
                .then(left.id.cmp(&right.id))
        });
        let mut out = Vec::new();
        let mut levers = world.levers.clone();
        let council: Vec<AccountId> = world.council.iter().map(|seat| seat.account).collect();
        for proposal in due {
            if !skip_misses {
                out.extend(miss_effects(&council, proposal));
            }
            let size = i64::try_from(council.len()).unwrap_or(i64::MAX);
            let passed = rules::proposal_passes(proposal.yes, size, rules.pass_ratio)
                && terra_core::economy::civic::validate_lever(
                    proposal.lever,
                    &proposal.value,
                    rules.bundle,
                )
                .is_ok()
                && apply_lever(&mut levers, proposal.lever, &proposal.value);
            if passed {
                out.push(Effect::SetLevers {
                    levers: levers.clone(),
                });
            }
            let passed = passed && levers_contain(&levers, proposal.lever, &proposal.value);
            out.push(Effect::CloseProposal {
                id: proposal.id,
                passed,
            });
            out.extend(result_notices(world, proposal, passed));
        }
        out
    }

    fn inactivity_step(world: &World, rules: &Rules<'_>) -> Vec<Effect> {
        let limit = world.levers.inactivity_n;
        let mut out = Vec::new();
        let mut removed = Vec::new();
        for seat in &world.council {
            if rules::missed_enough(seat.missed, limit) {
                out.push(Effect::RemoveCouncillor {
                    account: seat.account,
                });
                removed.push(seat.account);
            }
        }
        let mut council: Vec<AccountId> = world
            .council
            .iter()
            .map(|seat| seat.account)
            .filter(|account| !removed.contains(account))
            .collect();
        for account in &removed {
            if let Some(runner) = next_runner(world, &council) {
                out.push(Effect::SeatRunner { account: runner });
                council.push(runner);
            }
            out.push(Effect::Notify {
                account: *account,
                kind: "council_removed",
                payload: serde_json::json!({ "city_id": world.city.get() }),
            });
        }
        let min = usize::try_from(rules.min_members).unwrap_or(usize::MAX);
        if !world.npc && council.len() < min {
            out.push(Effect::SetNpc {
                levers: rules.defaults.clone(),
            });
        }
        out
    }

    fn miss_effects(council: &[AccountId], proposal: &Proposal) -> Vec<Effect> {
        council
            .iter()
            .copied()
            .map(|account| {
                if proposal.voters.contains(&account) {
                    Effect::ResetMissed { account }
                } else {
                    Effect::IncMissed { account }
                }
            })
            .collect()
    }

    fn result_notices(world: &World, proposal: &Proposal, passed: bool) -> Vec<Effect> {
        let payload = serde_json::json!({
            "proposal_id": proposal.id,
            "passed": passed,
        });
        let mut out: Vec<Effect> = world
            .members
            .iter()
            .copied()
            .map(|account| Effect::Notify {
                account,
                kind: "proposal_result",
                payload: payload.clone(),
            })
            .collect();
        out.push(Effect::CityEvent {
            kind: "proposal_result",
            proposal_id: Some(proposal.id),
            data: serde_json::json!({
                "passed": passed,
                "lever": proposal.lever.as_str(),
            }),
        });
        out
    }

    fn member_notices(world: &World, election: ElectionId, phase: ElectionPhase) -> Vec<Effect> {
        let payload = serde_json::json!({
            "city_id": world.city.get(),
            "election_id": election,
            "phase": phase.as_str(),
        });
        world
            .members
            .iter()
            .copied()
            .map(|account| Effect::Notify {
                account,
                kind: "election_notice",
                payload: payload.clone(),
            })
            .collect()
    }

    fn next_runner(world: &World, council: &[AccountId]) -> Option<AccountId> {
        world
            .ranking
            .iter()
            .copied()
            .find(|account| !world.elected.contains(account) && !council.contains(account))
    }

    fn rank(candidates: &[Candidate]) -> Vec<AccountId> {
        let mut rows = candidates.to_vec();
        rows.sort_by(|left, right| {
            right
                .votes
                .cmp(&left.votes)
                .then(left.at.cmp(&right.at))
                .then(left.account.cmp(&right.account))
        });
        rows.into_iter().map(|row| row.account).collect()
    }

    fn closes_election(effect: &Effect) -> bool {
        matches!(
            effect,
            Effect::CloseElection { .. }
                | Effect::SetPhase {
                    phase: ElectionPhase::Closed,
                    ..
                }
        )
    }

    fn member_count(world: &World) -> u32 {
        u32::try_from(world.members.len()).unwrap_or(u32::MAX)
    }

    fn seat_mut(world: &mut World, account: AccountId) -> Option<&mut Seat> {
        world
            .council
            .iter_mut()
            .find(|seat| seat.account == account)
    }

    fn election_mut(world: &mut World, id: ElectionId) -> Option<&mut Election> {
        world.election.as_mut().filter(|election| election.id == id)
    }

    fn levers_contain(levers: &CityLevers, lever: Lever, value: &Value) -> bool {
        match lever {
            Lever::PropertyTaxRate => value
                .as_f64()
                .is_some_and(|rate| same_rate(rate, levers.property_tax_rate)),
            Lever::SalesTaxRate => value
                .as_f64()
                .is_some_and(|rate| same_rate(rate, levers.sales_tax_rate)),
            Lever::InactivityN => json_u32(value) == Some(levers.inactivity_n),
            Lever::Zoning => zoning_from(value).is_some_and(|map| map == levers.zoning),
            Lever::Budget => json_map::<f64>(value).is_some_and(|map| map == levers.budget),
        }
    }

    /// Writes `value` onto `levers`. Returns false when the JSON shape is wrong.
    fn apply_lever(levers: &mut CityLevers, lever: Lever, value: &Value) -> bool {
        match lever {
            Lever::PropertyTaxRate => {
                let Some(rate) = value.as_f64() else {
                    return false;
                };
                levers.property_tax_rate = rate;
            }
            Lever::SalesTaxRate => {
                let Some(rate) = value.as_f64() else {
                    return false;
                };
                levers.sales_tax_rate = rate;
            }
            Lever::InactivityN => {
                let Some(limit) = json_u32(value) else {
                    return false;
                };
                levers.inactivity_n = limit;
            }
            Lever::Zoning => {
                let Some(zoning) = zoning_from(value) else {
                    return false;
                };
                levers.zoning = zoning;
            }
            Lever::Budget => {
                let Some(budget) = json_map(value) else {
                    return false;
                };
                levers.budget = budget;
            }
        }
        true
    }

    fn same_rate(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-12
    }

    fn json_u32(value: &Value) -> Option<u32> {
        value
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .or_else(|| value.as_i64().and_then(|number| u32::try_from(number).ok()))
    }

    fn json_map<T: serde::de::DeserializeOwned>(value: &Value) -> Option<BTreeMap<String, T>> {
        serde_json::from_value(value.clone()).ok()
    }

    /// `validate_lever` accepts a category array. `city_state.zoning` is a map,
    /// so an array becomes the citywide entry `*`.
    fn zoning_from(value: &Value) -> Option<BTreeMap<String, Vec<String>>> {
        if let Some(map) = json_map::<Vec<String>>(value) {
            return Some(map);
        }
        let list = value.as_array()?;
        let mut categories = Vec::with_capacity(list.len());
        for item in list {
            categories.push(item.as_str()?.to_owned());
        }
        Some(BTreeMap::from([(String::from("*"), categories)]))
    }
}

mod stage {
    use anyhow::Context;
    use chrono::{DateTime, Datelike, NaiveDate, Utc};
    use futures::future::BoxFuture;
    use terra_core::cel::CompiledBundle;
    use terra_core::config_watch::{CityLevers, put_city_levers};
    use terra_core::domain::{AccountId, CityId, ElectionId, ElectionPhase};
    use uuid::Uuid;

    use super::model::{self, Effect, Rules, When, World};
    use super::rules;
    use crate::ctx::{CityCtx, CityEvent, Stage};

    /// Civic stage. The pipeline runs it after hazards and before the diary.
    ///
    /// All statements are in `terra_db::tick_civic` and `terra_db::civic`.
    #[derive(Debug, Default)]
    pub struct Civic;

    impl Stage for Civic {
        fn name(&self) -> &'static str {
            "civic"
        }

        fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
            Box::pin(async move { run_civic(ctx).await })
        }
    }

    async fn run_civic(ctx: &mut CityCtx) -> anyhow::Result<()> {
        let city = ctx.city.id;
        let members = refresh_members(ctx, city).await?;
        if !ctx.config.bundle().features.flags.civic {
            return Ok(());
        }
        let now = ctx.hour.end().unwrap_or_else(|| ctx.hour.start());
        let when = When {
            now,
            local_date: ctx.local.date,
            local_hour: ctx.local.hour,
            daily: ctx.local.daily,
        };
        if when.local_hour != 0 && !proposals_due(ctx, city, now).await? {
            return Ok(());
        }
        let world = load(ctx, city, &members).await?;
        let seats = seat_count(world.members.len(), ctx.config.as_ref())?;
        let defaults = rules::npc_levers(
            &ctx.config.bundle().economy.default_taxes,
            &ctx.config.bundle().civic.levers,
        );
        let planned = {
            let civic_rules = Rules {
                election: &ctx.config.bundle().civic.election,
                pass_ratio: ctx.config.bundle().civic.proposal.pass_ratio,
                min_members: ctx.config.bundle().civic.min_members_for_player_council,
                seats,
                defaults: &defaults,
                bundle: ctx.config.bundle(),
            };
            // Ids are derived from the city-hour, so a replay of the hour
            // plans the same rows.
            let mut counter = 0_u32;
            let stamp = ctx
                .hour
                .start()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let mut ids = || {
                counter += 1;
                Uuid::new_v5(
                    &crate::idem::TICK_NS,
                    format!("civic:{}:{stamp}:{counter}", city.get()).as_bytes(),
                )
            };
            model::effects(&world, &when, &civic_rules, &mut ids)
        };
        persist(ctx, city, &planned).await
    }

    fn seat_count(members: usize, bundle: &CompiledBundle) -> anyhow::Result<u32> {
        let count = u32::try_from(members).unwrap_or(u32::MAX);
        #[allow(clippy::cast_precision_loss)]
        let members = f64::from(count);
        terra_core::economy::civic::council_size(members, bundle).context("council size")
    }

    async fn refresh_members(ctx: &mut CityCtx, city: CityId) -> anyhow::Result<Vec<AccountId>> {
        let members = terra_db::tick_civic::refresh_members(&mut ctx.tx, city)
            .await
            .context("refresh city members")?;
        let count = i32::try_from(members.len()).context("member count does not fit")?;
        ctx.city.members = count;
        ctx.metrics.members = i64::from(count);
        if count > 0 {
            crate::store::mark_active(&mut ctx.tx, city.get())
                .await
                .context("mark city active")?;
        }
        Ok(members)
    }

    async fn proposals_due(
        ctx: &mut CityCtx,
        city: CityId,
        now: DateTime<Utc>,
    ) -> anyhow::Result<bool> {
        terra_db::tick_civic::proposals_due(&mut ctx.tx, city, now)
            .await
            .context("list proposals due to close")
    }

    async fn load(ctx: &mut CityCtx, city: CityId, members: &[AccountId]) -> anyhow::Result<World> {
        let country = ctx.city.country.trim().to_owned();
        let tz = ctx.city.tz.clone();
        let state = load_state(ctx, city).await?;
        let council = load_council(ctx, city).await?;
        let elections = load_election_rows(ctx, city).await?;
        let election = load_active(ctx, &elections, &country, &tz).await?;
        let (elected, ranking) = load_slate(ctx, &elections, &tz, members.len()).await?;
        let proposals = load_proposals(ctx, city).await?;
        Ok(World {
            city,
            country,
            members: members.to_vec(),
            council,
            elected,
            ranking,
            npc: state.npc,
            levers: state.levers,
            election,
            proposals,
            kv_version: 0,
        })
    }

    struct StoredState {
        npc: bool,
        levers: CityLevers,
    }

    async fn load_state(ctx: &mut CityCtx, city: CityId) -> anyhow::Result<StoredState> {
        let row = terra_db::tick_civic::council_state(&mut ctx.tx, city)
            .await
            .map_err(|_| anyhow::anyhow!("city state is missing"))?;
        Ok(StoredState {
            npc: row.npc,
            levers: CityLevers {
                property_tax_rate: row.property_tax_rate,
                sales_tax_rate: row.sales_tax_rate,
                zoning: serde_json::from_value(row.zoning).unwrap_or_default(),
                inactivity_n: u32::try_from(row.inactivity_n.max(0)).unwrap_or(0),
                budget: serde_json::from_value(row.budget).unwrap_or_default(),
            },
        })
    }

    async fn load_council(ctx: &mut CityCtx, city: CityId) -> anyhow::Result<Vec<model::Seat>> {
        Ok(terra_db::tick_civic::council(&mut ctx.tx, city)
            .await
            .context("load council")?
            .into_iter()
            .map(|seat| model::Seat {
                account: seat.account,
                since: seat.since,
                missed: seat.missed,
            })
            .collect())
    }

    type ElectionRow = terra_db::tick_civic::ElectionLoad;

    async fn load_election_rows(
        ctx: &mut CityCtx,
        city: CityId,
    ) -> anyhow::Result<Vec<ElectionRow>> {
        terra_db::tick_civic::elections(&mut ctx.tx, city)
            .await
            .context("load elections")
    }

    async fn load_active(
        ctx: &mut CityCtx,
        rows: &[ElectionRow],
        country: &str,
        tz: &str,
    ) -> anyhow::Result<Option<model::Election>> {
        let rules = &ctx.config.bundle().civic.election;
        let Some(active) = rules::active_year(ctx.local.date, country, rules) else {
            return Ok(None);
        };
        let Some(row) = rows.iter().find(|row| close_year(row, tz) == Some(active)) else {
            return Ok(None);
        };
        election_from_row(ctx, row, tz).await
    }

    fn close_year(row: &ElectionRow, tz: &str) -> Option<i32> {
        rules::local_date(row.closes_at, tz).map(|date| date.year())
    }

    async fn election_from_row(
        ctx: &mut CityCtx,
        row: &ElectionRow,
        tz: &str,
    ) -> anyhow::Result<Option<model::Election>> {
        let phase: ElectionPhase = row
            .phase
            .parse()
            .map_err(|_| anyhow::anyhow!("unknown election phase"))?;
        let candidates = load_candidates(ctx, row.id).await?;
        Ok(Some(model::Election {
            id: row.id,
            year: close_year(row, tz).unwrap_or(ctx.local.date.year()),
            phase,
            notice: local_day(row.notice_at, tz)?,
            candidacy: local_day(row.candidacy_at, tz)?,
            voting: local_day(row.voting_at, tz)?,
            closes: local_day(row.closes_at, tz)?,
            candidates,
        }))
    }

    async fn load_slate(
        ctx: &mut CityCtx,
        rows: &[ElectionRow],
        tz: &str,
        members: usize,
    ) -> anyhow::Result<(Vec<AccountId>, Vec<AccountId>)> {
        let year = ctx.local.date.year();
        let Some(row) = rows.iter().find(|row| {
            row.phase == ElectionPhase::Closed.as_str()
                && matches!(close_year(row, tz), Some(found) if found == year || found == year - 1)
        }) else {
            return Ok((Vec::new(), Vec::new()));
        };
        let ranked = load_candidates(ctx, row.id).await?;
        let ranking: Vec<AccountId> = ranked.iter().map(|row| row.account).collect();
        let seats =
            usize::try_from(seat_count(members, ctx.config.as_ref())?).unwrap_or(ranking.len());
        Ok((ranking.iter().copied().take(seats).collect(), ranking))
    }

    async fn load_candidates(
        ctx: &mut CityCtx,
        election: ElectionId,
    ) -> anyhow::Result<Vec<model::Candidate>> {
        Ok(terra_db::tick_civic::candidates(&mut ctx.tx, election)
            .await
            .context("load candidates")?
            .into_iter()
            .map(|row| model::Candidate {
                account: row.account,
                votes: row.votes,
                at: row.at,
            })
            .collect())
    }

    async fn load_proposals(
        ctx: &mut CityCtx,
        city: CityId,
    ) -> anyhow::Result<Vec<model::Proposal>> {
        let rows = terra_db::tick_civic::open_proposals(&mut ctx.tx, city)
            .await
            .context("load open proposals")?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let yes = row.votes.iter().filter(|(_, yes)| *yes).count();
            out.push(model::Proposal {
                id: row.id,
                lever: row
                    .lever
                    .parse()
                    .map_err(|_| anyhow::anyhow!("unknown lever"))?,
                value: row.value,
                open: row.status == "open",
                closes_at: row.closes_at,
                voters: row.votes.into_iter().map(|(account, _)| account).collect(),
                yes: i64::try_from(yes).unwrap_or(i64::MAX),
            });
        }
        Ok(out)
    }

    async fn persist(ctx: &mut CityCtx, city: CityId, effects: &[Effect]) -> anyhow::Result<()> {
        for effect in effects {
            apply_effect(ctx, city, effect).await?;
        }
        Ok(())
    }

    async fn apply_effect(ctx: &mut CityCtx, city: CityId, effect: &Effect) -> anyhow::Result<()> {
        match effect {
            Effect::MarkActive => crate::store::mark_active(&mut ctx.tx, city.get())
                .await
                .context("mark city active"),
            Effect::OpenElection {
                id,
                notice,
                candidacy,
                voting,
                closes,
                ..
            } => insert_election(ctx, city, *id, *notice, *candidacy, *voting, *closes).await,
            Effect::SetPhase { id, phase } => set_phase(ctx, *id, *phase).await,
            Effect::CloseElection { id, winners, .. } => {
                set_phase(ctx, *id, ElectionPhase::Closed).await?;
                replace_council(ctx, city, winners).await?;
                set_npc(ctx, city, false).await
            }
            Effect::SetNpc { levers } => {
                terra_db::tick_civic::clear_council(&mut ctx.tx, city)
                    .await
                    .context("clear council")?;
                write_levers(ctx, city, Some(true), levers).await
            }
            Effect::CloseProposal { id, passed } => {
                let status = if *passed { "passed" } else { "rejected" };
                terra_db::tick_civic::set_proposal_status(&mut ctx.tx, *id, status)
                    .await
                    .map_err(|_| anyhow::anyhow!("proposal is missing"))
            }
            Effect::SetLevers { levers } => write_levers(ctx, city, None, levers).await,
            Effect::ResetMissed { account } => {
                terra_db::civic::reset_missed_votes(&mut ctx.tx, city, *account)
                    .await
                    .map_err(|_| anyhow::anyhow!("councillor is missing"))
            }
            Effect::IncMissed { account } => {
                terra_db::civic::inc_missed_votes(&mut ctx.tx, city, *account)
                    .await
                    .map(|_| ())
                    .map_err(|_| anyhow::anyhow!("councillor is missing"))
            }
            Effect::RemoveCouncillor { account } => {
                terra_db::civic::remove_council_member(&mut ctx.tx, city, *account)
                    .await
                    .context("remove councillor")?;
                Ok(())
            }
            Effect::SeatRunner { account } => {
                terra_db::civic::add_council_member(&mut ctx.tx, city, *account, ctx.hour.start())
                    .await
                    .context("add councillor")?;
                Ok(())
            }
            Effect::Notify {
                account,
                kind,
                payload,
            } => {
                ctx.push_notify(*account, kind, payload.clone());
                Ok(())
            }
            Effect::CityEvent {
                kind,
                proposal_id,
                data,
            } => {
                ctx.events.push(CityEvent {
                    kind: (*kind).to_owned(),
                    plot_id: None,
                    business_id: None,
                    proposal_id: *proposal_id,
                    data: data.clone(),
                });
                Ok(())
            }
        }
    }

    async fn set_phase(
        ctx: &mut CityCtx,
        id: ElectionId,
        phase: ElectionPhase,
    ) -> anyhow::Result<()> {
        terra_db::tick_civic::set_phase(&mut ctx.tx, id, phase)
            .await
            .map_err(|_| anyhow::anyhow!("election is missing"))
    }

    async fn insert_election(
        ctx: &mut CityCtx,
        city: CityId,
        id: ElectionId,
        notice: NaiveDate,
        candidacy: NaiveDate,
        voting: NaiveDate,
        closes: NaiveDate,
    ) -> anyhow::Result<()> {
        let tz = ctx.city.tz.clone();
        terra_db::tick_civic::insert_election(
            &mut ctx.tx,
            id,
            city,
            midnight(notice, &tz)?,
            midnight(candidacy, &tz)?,
            midnight(voting, &tz)?,
            midnight(closes, &tz)?,
        )
        .await
        .context("insert election")
    }

    async fn replace_council(
        ctx: &mut CityCtx,
        city: CityId,
        winners: &[AccountId],
    ) -> anyhow::Result<()> {
        terra_db::tick_civic::clear_council(&mut ctx.tx, city)
            .await
            .context("clear council")?;
        let since = ctx.hour.start();
        for account in winners {
            terra_db::civic::add_council_member(&mut ctx.tx, city, *account, since)
                .await
                .context("add councillor")?;
        }
        Ok(())
    }

    async fn set_npc(ctx: &mut CityCtx, city: CityId, npc: bool) -> anyhow::Result<()> {
        terra_db::tick_civic::set_npc(&mut ctx.tx, city, npc)
            .await
            .map_err(|_| anyhow::anyhow!("city state is missing"))
    }

    async fn write_levers(
        ctx: &mut CityCtx,
        city: CityId,
        npc: Option<bool>,
        levers: &CityLevers,
    ) -> anyhow::Result<()> {
        let npc_flag = match npc {
            Some(value) => value,
            None => terra_db::tick_civic::npc_flag(&mut ctx.tx, city)
                .await
                .map_err(|_| anyhow::anyhow!("city state is missing"))?,
        };
        let inactivity = i16::try_from(levers.inactivity_n).context("inactivity does not fit")?;
        let zoning = serde_json::to_value(&levers.zoning).context("encode zoning")?;
        let budget = serde_json::to_value(&levers.budget).context("encode budget")?;
        terra_db::tick_civic::write_levers(
            &mut ctx.tx,
            city,
            levers.property_tax_rate,
            levers.sales_tax_rate,
            &zoning,
            inactivity,
            npc_flag,
            &budget,
        )
        .await
        .map_err(|_| anyhow::anyhow!("city state is missing"))?;
        publish_levers(ctx, city, levers).await?;
        ctx.city.property_tax_rate = levers.property_tax_rate;
        ctx.city.sales_tax_rate = levers.sales_tax_rate;
        ctx.city_levers = Some(levers.clone());
        Ok(())
    }

    async fn publish_levers(
        ctx: &CityCtx,
        city: CityId,
        levers: &CityLevers,
    ) -> anyhow::Result<()> {
        let Some(nats) = &ctx.nats else {
            tracing::warn!(
                city_id = city.get(),
                "city levers kept in city_state; nats is not connected"
            );
            return Ok(());
        };
        put_city_levers(nats, city, levers)
            .await
            .context("write city lever overlay")?;
        Ok(())
    }

    fn local_day(ts: DateTime<Utc>, tz: &str) -> anyhow::Result<NaiveDate> {
        rules::local_date(ts, tz).ok_or_else(|| anyhow::anyhow!("unknown time zone"))
    }

    fn midnight(date: NaiveDate, tz: &str) -> anyhow::Result<DateTime<Utc>> {
        rules::local_midnight(date, tz).ok_or_else(|| anyhow::anyhow!("unknown time zone"))
    }
}
/// Pipeline entry. The implementation is [`Civic`].
pub use stage::Civic;

/// Static stage value used by the pipeline.
pub static STAGE: Civic = Civic;

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::too_many_lines,
    clippy::float_cmp,
    clippy::assert_is_empty
)]
mod tests {
    use std::collections::BTreeMap;

    use chrono::{NaiveDate, TimeZone, Utc};
    use terra_core::config::{DefaultTaxes, ElectionRules, InactivityLever, Levers, MonthDay};
    use terra_core::config_watch::CityLevers;
    use terra_core::domain::{AccountId, CityId, ElectionPhase, Lever, ProposalId};
    use uuid::Uuid;

    use super::model::{self, Candidate, Effect, Election, Proposal, Rules, Seat, When, World};
    use super::rules;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("date")
    }

    fn when(day: NaiveDate, hour: u8) -> When {
        When {
            now: day
                .and_hms_opt(u32::from(hour), 0, 0)
                .expect("time")
                .and_utc(),
            local_date: day,
            local_hour: hour,
            daily: hour == 0,
        }
    }

    fn account(n: u128) -> AccountId {
        AccountId::from_uuid(Uuid::from_u128(n))
    }

    fn rules_calendar() -> ElectionRules {
        let mut calendar = BTreeMap::new();
        calendar.insert("HU".to_owned(), MonthDay { month: 10, day: 1 });
        calendar.insert("default".to_owned(), MonthDay { month: 11, day: 1 });
        ElectionRules {
            notice_days: 14,
            candidacy_days: 7,
            voting_days: 3,
            residency_days_to_vote: 30,
            calendar,
        }
    }

    fn taxes() -> DefaultTaxes {
        DefaultTaxes {
            property_rate_per_year: 0.006,
            sales_rate: 0.08,
        }
    }

    fn lever_cfg() -> Levers {
        Levers {
            property_tax_rate: terra_core::config::MinMax {
                min: 0.0,
                max: 0.03,
            },
            sales_tax_rate: terra_core::config::MinMax {
                min: 0.0,
                max: 0.25,
            },
            inactivity_n: InactivityLever {
                min: 2,
                max: 20,
                default: 5,
            },
            budget: terra_core::config::BudgetLever {
                items: vec!["parks".to_owned(), "roads".to_owned(), "buses".to_owned()],
                sum: 1.0,
            },
            zoning: terra_core::config::ZoningLever {
                categories_from: "businesses.categories".to_owned(),
            },
        }
    }

    fn defaults() -> CityLevers {
        rules::npc_levers(&taxes(), &lever_cfg())
    }

    fn seats(members: usize) -> u32 {
        #[allow(clippy::cast_precision_loss)]
        let count = members as f64;
        terra_core::economy::civic::council_size(count, compiled()).expect("seats")
    }

    fn world(members: usize, npc: bool) -> World {
        World {
            city: CityId::new(37244),
            country: "HU".to_owned(),
            members: (1..=members)
                .map(|n| account(u128::try_from(n).expect("n")))
                .collect(),
            council: Vec::new(),
            elected: Vec::new(),
            ranking: Vec::new(),
            npc,
            levers: defaults(),
            election: None,
            proposals: Vec::new(),
            kv_version: 0,
        }
    }

    fn compiled() -> &'static terra_core::cel::CompiledBundle {
        use std::sync::OnceLock;
        static CELL: OnceLock<terra_core::cel::CompiledBundle> = OnceLock::new();
        CELL.get_or_init(|| {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
            let raw = terra_core::config::Bundle::load_dir(&dir).expect("config");
            terra_core::cel::CompiledBundle::compile(&raw).expect("compile")
        })
    }

    fn play(world: &World, day: NaiveDate, hour: u8) -> (World, Vec<Effect>) {
        let levers = defaults();
        let calendar = rules_calendar();
        let bundle = compiled();
        let rules = Rules {
            election: &calendar,
            pass_ratio: 0.5,
            min_members: 3,
            seats: seats(world.members.len()),
            defaults: &levers,
            bundle: bundle.bundle(),
        };
        let clock = when(day, hour);
        let mut next_id = 100_u128;
        let mut ids = || {
            next_id += 1;
            Uuid::from_u128(next_id)
        };
        let planned = model::effects(world, &clock, &rules, &mut ids);
        let mut updated = world.clone();
        model::apply(&mut updated, &planned, clock.now);
        (updated, planned)
    }

    #[test]
    fn hu_and_default_calendars_pick_different_phases() {
        let rules = rules_calendar();
        let hu = rules::schedule("HU", 2026, &rules).expect("hu");
        let fallback = rules::schedule("ZZ", 2026, &rules).expect("default");
        assert_eq!(hu.closes, date(2026, 10, 1));
        assert_eq!(hu.voting, date(2026, 9, 28));
        assert_eq!(hu.candidacy, date(2026, 9, 21));
        assert_eq!(hu.notice, date(2026, 9, 7));
        assert_eq!(fallback.closes, date(2026, 11, 1));
        assert_eq!(fallback.voting, date(2026, 10, 29));
        assert_eq!(fallback.candidacy, date(2026, 10, 22));
        assert_eq!(fallback.notice, date(2026, 10, 8));
        assert_eq!(rules::phase_on(hu, date(2026, 9, 6)), None);
        assert_eq!(
            rules::phase_on(hu, date(2026, 9, 7)),
            Some(ElectionPhase::Notice)
        );
        assert_eq!(
            rules::phase_on(hu, date(2026, 9, 20)),
            Some(ElectionPhase::Notice)
        );
        assert_eq!(
            rules::phase_on(hu, date(2026, 9, 21)),
            Some(ElectionPhase::Candidacy)
        );
        assert_eq!(
            rules::phase_on(hu, date(2026, 9, 28)),
            Some(ElectionPhase::Voting)
        );
        assert_eq!(
            rules::phase_on(hu, date(2026, 10, 1)),
            Some(ElectionPhase::Closed)
        );
        assert_eq!(rules::phase_on(fallback, date(2026, 10, 1)), None);
        assert_eq!(
            rules::phase_on(fallback, date(2026, 10, 10)),
            Some(ElectionPhase::Notice)
        );
        assert_eq!(rules::active_year(date(2026, 9, 6), "HU", &rules), None);
        assert_eq!(
            rules::active_year(date(2026, 9, 7), "HU", &rules),
            Some(2026)
        );
        assert_eq!(rules::active_year(date(2026, 1, 15), "HU", &rules), None);
    }

    #[test]
    fn budapest_midnight_round_trips_across_dst() {
        let summer = date(2026, 10, 1);
        let summer_utc = rules::local_midnight(summer, "Europe/Budapest").expect("summer");
        assert_eq!(
            summer_utc,
            Utc.with_ymd_and_hms(2026, 9, 30, 22, 0, 0)
                .single()
                .expect("utc")
        );
        assert_eq!(
            rules::local_date(summer_utc, "Europe/Budapest"),
            Some(summer)
        );
        let winter = date(2026, 1, 15);
        let winter_utc = rules::local_midnight(winter, "Europe/Budapest").expect("winter");
        assert_eq!(
            winter_utc,
            Utc.with_ymd_and_hms(2026, 1, 14, 23, 0, 0)
                .single()
                .expect("utc")
        );
        assert_eq!(
            rules::local_date(winter_utc, "Europe/Budapest"),
            Some(winter)
        );
    }

    #[test]
    fn council_size_follows_the_contract_expression() {
        assert_eq!(seats(5), 3);
        assert_eq!(seats(40), 3);
        assert_eq!(seats(100), 5);
        assert_eq!(seats(400), 15);
    }

    #[test]
    fn pass_ratio_is_strict_and_abstentions_count_as_no() {
        assert!(!rules::proposal_passes(1, 2, 0.5));
        assert!(rules::proposal_passes(2, 3, 0.5));
        assert!(!rules::proposal_passes(2, 5, 0.5));
        assert!(rules::proposal_passes(3, 5, 0.5));
        assert!(!rules::proposal_passes(1, 0, 0.5));
    }

    #[test]
    fn default_budget_sums_to_the_configured_total() {
        let levers = defaults();
        let sum: f64 = levers.budget.values().sum();
        assert!((sum - 1.0).abs() < 1e-9);
        assert_eq!(levers.property_tax_rate, 0.006);
        assert_eq!(levers.inactivity_n, 5);
    }

    #[test]
    fn election_advances_when_the_clock_moves() {
        let mut city = world(5, true);
        let (next, planned) = play(&city, date(2026, 9, 6), 0);
        assert!(next.election.is_none());
        assert!(
            planned
                .iter()
                .all(|effect| !matches!(effect, Effect::OpenElection { .. }))
        );

        let (next, planned) = play(&city, date(2026, 9, 7), 0);
        assert_eq!(
            next.election.as_ref().map(|row| row.phase),
            Some(ElectionPhase::Notice)
        );
        assert!(planned.iter().any(|effect| matches!(
            effect,
            Effect::Notify {
                kind: "election_notice",
                ..
            }
        )));
        city = next;

        let (next, _) = play(&city, date(2026, 9, 8), 15);
        assert_eq!(
            next.election.as_ref().map(|row| row.phase),
            Some(ElectionPhase::Notice)
        );

        let (next, _) = play(&city, date(2026, 9, 21), 0);
        assert_eq!(
            next.election.as_ref().map(|row| row.phase),
            Some(ElectionPhase::Candidacy)
        );
        city = next;

        let (next, _) = play(&city, date(2026, 9, 28), 0);
        assert_eq!(
            next.election.as_ref().map(|row| row.phase),
            Some(ElectionPhase::Voting)
        );
        city = next;
        if let Some(election) = city.election.as_mut() {
            election.candidates = vec![
                candidate(1, 5, 1),
                candidate(2, 3, 2),
                candidate(3, 3, 3),
                candidate(4, 1, 4),
            ];
        }

        let (next, planned) = play(&city, date(2026, 10, 1), 0);
        assert!(!next.npc);
        assert_eq!(
            next.council
                .iter()
                .map(|seat| seat.account)
                .collect::<Vec<_>>(),
            vec![account(1), account(2), account(3)]
        );
        assert!(planned.iter().any(|effect| matches!(
            effect,
            Effect::CityEvent {
                kind: "election_result",
                ..
            }
        )));
        assert_eq!(next.ranking.last().copied(), Some(account(4)));
    }

    #[test]
    fn tie_breaks_by_earliest_candidacy_then_account() {
        let mut city = world(5, true);
        let schedule = rules::schedule("HU", 2026, &rules_calendar()).expect("schedule");
        city.election = Some(Election {
            id: terra_core::domain::ElectionId::from_uuid(Uuid::from_u128(50)),
            year: 2026,
            phase: ElectionPhase::Voting,
            notice: schedule.notice,
            candidacy: schedule.candidacy,
            voting: schedule.voting,
            closes: schedule.closes,
            candidates: vec![candidate(2, 4, 2), candidate(1, 4, 1), candidate(3, 4, 1)],
        });
        let (next, _) = play(&city, date(2026, 10, 1), 0);
        assert_eq!(
            next.council
                .iter()
                .map(|seat| seat.account)
                .collect::<Vec<_>>(),
            vec![account(1), account(3), account(2)]
        );
    }

    #[test]
    fn too_few_candidates_keeps_the_npc_council() {
        let mut city = world(5, true);
        let schedule = rules::schedule("HU", 2026, &rules_calendar()).expect("schedule");
        city.npc = false;
        city.council = vec![seat(9, 0)];
        city.election = Some(open_election(
            schedule,
            ElectionPhase::Voting,
            vec![candidate(1, 2, 1), candidate(2, 1, 2)],
        ));
        let (next, _) = play(&city, date(2026, 10, 1), 0);
        assert!(next.npc);
        assert!(next.council.is_empty());
        assert!(next.kv_version >= 1);
    }

    #[test]
    fn a_city_below_the_minimum_skips_the_election() {
        let city = world(2, true);
        let (next, planned) = play(&city, date(2026, 9, 7), 0);
        assert!(next.election.is_none());
        assert!(
            planned
                .iter()
                .all(|effect| !matches!(effect, Effect::OpenElection { .. }))
        );
    }

    #[test]
    fn a_passing_tax_proposal_writes_a_new_lever_version() {
        let mut city = world(5, false);
        city.council = vec![seat(1, 0), seat(2, 0), seat(3, 0), seat(4, 0), seat(5, 0)];
        city.proposals.push(proposal(
            9,
            Lever::PropertyTaxRate,
            serde_json::json!(0.01),
            3,
            &[1, 2, 3],
        ));
        let (next, planned) = play(&city, date(2026, 6, 1), 15);
        assert!((next.levers.property_tax_rate - 0.01).abs() < 1e-12);
        assert_eq!(next.kv_version, 1);
        assert!(
            planned
                .iter()
                .any(|effect| matches!(effect, Effect::CloseProposal { passed: true, .. }))
        );
        assert!(planned.iter().any(|effect| matches!(
            effect,
            Effect::Notify {
                kind: "proposal_result",
                ..
            }
        )));
        assert!(planned.iter().any(|effect| matches!(
            effect,
            Effect::CityEvent {
                kind: "proposal_result",
                ..
            }
        )));
    }

    #[test]
    fn a_short_majority_rejects_without_touching_the_cache() {
        let mut city = world(5, false);
        city.council = vec![seat(1, 0), seat(2, 0), seat(3, 0), seat(4, 0), seat(5, 0)];
        city.proposals.push(proposal(
            9,
            Lever::PropertyTaxRate,
            serde_json::json!(0.02),
            2,
            &[1, 2],
        ));
        let (next, _) = play(&city, date(2026, 6, 1), 0);
        assert!((next.levers.property_tax_rate - 0.006).abs() < 1e-12);
        assert_eq!(next.kv_version, 0);
    }

    #[test]
    fn a_missed_vote_removes_a_councillor_and_seats_the_runner_up() {
        let mut city = world(5, false);
        city.council = vec![seat(1, 1), seat(2, 0), seat(3, 0)];
        city.elected = vec![account(1), account(2), account(3)];
        city.ranking = vec![account(1), account(2), account(3), account(4)];
        city.levers.inactivity_n = 2;
        city.proposals.push(proposal(
            3,
            Lever::SalesTaxRate,
            serde_json::json!(0.1),
            1,
            &[2],
        ));
        let (next, planned) = play(&city, date(2026, 6, 2), 8);
        let seated: Vec<_> = next.council.iter().map(|row| row.account).collect();
        assert!(seated.contains(&account(4)));
        assert!(!seated.contains(&account(1)));
        assert!(planned.iter().any(|effect| matches!(
            effect,
            Effect::Notify { kind: "council_removed", account: who, .. } if *who == account(1)
        )));
        assert!(!next.npc);
        assert_eq!(next.council.len(), 3);
    }

    #[test]
    fn dropping_below_the_minimum_restores_the_npc_council() {
        let mut city = world(5, false);
        city.council = vec![seat(1, 4), seat(2, 4)];
        city.elected = vec![account(1), account(2)];
        city.ranking = vec![account(1), account(2)];
        city.levers.inactivity_n = 5;
        city.proposals.push(proposal(
            4,
            Lever::InactivityN,
            serde_json::json!(5),
            0,
            &[],
        ));
        let (next, _) = play(&city, date(2026, 6, 3), 0);
        assert!(next.npc);
        assert!(next.council.is_empty());
        assert!((next.levers.property_tax_rate - 0.006).abs() < 1e-12);
        assert!(next.kv_version >= 1);
    }

    fn candidate(id: u128, votes: i64, order: u32) -> Candidate {
        Candidate {
            account: account(id),
            votes,
            at: Utc
                .with_ymd_and_hms(2026, 9, 21, 0, 0, order)
                .single()
                .expect("candidacy"),
        }
    }

    fn seat(id: u128, missed: i16) -> Seat {
        Seat {
            account: account(id),
            since: Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("since"),
            missed,
        }
    }

    fn proposal(
        id: u128,
        lever: Lever,
        value: serde_json::Value,
        yes: i64,
        voters: &[u128],
    ) -> Proposal {
        Proposal {
            id: ProposalId::from_uuid(Uuid::from_u128(id)),
            lever,
            value,
            open: true,
            closes_at: Utc
                .with_ymd_and_hms(2026, 6, 1, 0, 0, 0)
                .single()
                .expect("closes"),
            voters: voters.iter().copied().map(account).collect(),
            yes,
        }
    }

    fn open_election(
        schedule: rules::ElectionSchedule,
        phase: ElectionPhase,
        candidates: Vec<Candidate>,
    ) -> Election {
        Election {
            id: terra_core::domain::ElectionId::from_uuid(Uuid::from_u128(70)),
            year: 2026,
            phase,
            notice: schedule.notice,
            candidacy: schedule.candidacy,
            voting: schedule.voting,
            closes: schedule.closes,
            candidates,
        }
    }
}
