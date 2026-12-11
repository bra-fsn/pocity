# 14 — Civic: councils, proposals and elections (API and tick stage)

**Wave:** 4.
**Depends on:** T11 (API foundation) and T15 (tick foundation and its
stage trait).
**Owns:**
- `crates/api/src/routes/civic.rs` and `crates/api/src/civic/**` (stubs
  from T11);
- `crates/tick/src/stages/civic.rs` (a stub from T15).

## Goal

Cities are run by their members:
- the residents elect a council every year, on staggered dates per
  country;
- the council changes a few public levers by majority vote;
- inactive councillors drop out;
- until a city has enough members, an NPC council keeps its defaults.

## Read first

- the "Politics v0" section of [docs/explanation/game-design.md](../../../explanation/game-design.md);
- [contracts/config.md](../../../reference/contracts/config.md): `civic.yaml` and the
  `config_city` KV overlay;
- [contracts/api.md](../../../reference/contracts/api.md): the Civic section;
- [contracts/events.md](../../../reference/contracts/events.md): the notifications
  `election_notice`, `proposal_result` and `council_removed`.

## Definitions

- **Member of a city:** owns at least one holding with status `owned` in
  it. `city_state.members` is recomputed by this stage each tick.
- **Resident days:** the days since the account's earliest current
  holding in that city was acquired. Voting needs `residency_days_to_vote`
  (30).
- **Player council:** activates when `members ≥
  min_members_for_player_council` **and** an election has completed.
  Until then `npc_council = true`, and the levers are the defaults:
  `economy.default_taxes` and the defaults in `civic.levers`.

## Spec: API (`routes/civic.rs`, `civic/*`)

| Endpoint | Rules |
|---|---|
| `GET /city/{id}/council` | Members (display names), `npc_council` and `inactivity_n` |
| `GET /city/{id}/proposals?status=` | Proposals with their tallies; the caller's vote if authenticated |
| `POST /city/{id}/proposals` | The caller must be a council member. Lever and value are checked with `economy::civic::validate_lever`. At most one open proposal per lever per city. `closes_at = now + proposal.duration_days` |
| `POST /proposals/{id}/vote` | Council member, proposal open, one vote per member; changing your vote is allowed until it closes |
| `GET /city/{id}/election` | The current or next election, with candidates and the caller's ballot |
| `POST /city/{id}/election/candidacy` | Member, phase `candidacy` |
| `POST /city/{id}/election/ballot` | Member with enough resident days, phase `voting`; the candidate must be in this election; one ballot, which can be changed until it closes |

## Spec: tick stage (`stages/civic.rs`)

It implements the `Stage` trait from T15. It runs **once per city per
tick hour**, but does daily work only at local hour 00:
1. **Members:** recompute `city_state.members`, and
   `game.active_cities` when it is above 0.
2. **Election calendar:**
   - When there is no election for this year and today is the notice
     date (election date − voting − candidacy − notice days), create one
     in phase `notice` and notify every member (`election_notice`).
   - Advance the phases on their dates: notice → candidacy → voting →
     closed.
   - **On close:** take the top `council_size(members)` candidates by
     votes. Break ties by earliest candidacy, then by account ID. Replace
     the council members, set `npc_council = false`, notify, and publish
     `city.<id>.event {kind:"election_result"}`.
   - Cities with fewer members than the minimum skip elections, and stay
     or become NPC councils.
3. **Proposals:**
   - Close proposals past `closes_at`.
   - A proposal **passes** if yes votes divided by council size is
     greater than `pass_ratio`. Non-voters count as no.
   - On pass:
     - apply the lever to `city_state`;
     - write the `config_city` KV overlay `{version+1, levers}` (the tick
       has the NATS handle in its stage context);
     - publish `proposal_result` and a city event.
   - Councillors who didn't vote on a closed proposal get
     `missed_votes += 1`; those who voted reset to 0.
4. **Inactivity:**
   - Remove councillors with `missed_votes ≥ city_state.inactivity_n`,
     and notify them (`council_removed`).
   - The next runner-up from the last election takes the seat, if any.
   - If the council drops below 3 members, the city reverts to an NPC
     council until the next election.

## Tests

- **Unit:** the election phase computation from dates, for HU and the
  default calendar.
- **Integration** (`#[ignore]`):
  - drive a city through notice, candidacy, voting and closed by setting
    the stage's clock;
  - a proposal passes and changes `property_tax_rate`, and the
    `config_city` KV gets a new version;
  - a councillor removed after N missed votes is replaced by the
    runner-up.

## Acceptance

Using the bot simulator or `psql` to create about 5 members in a test
city, with a fast-forwarded clock (`TICK_ACCELERATION`):
- an election completes;
- a council forms;
- a tax proposal passes;
- the city page (`GET /world/city/{id}`) shows the new rate;
- the next ticks charge property tax at the new rate.

## Review amendments (binding; they override anything above)

- **Write the KV overlay** through `terra_core::config_watch::put_city_levers`.
  `city_state` stays the source of truth.
- "Below 3 members" means `civic.min_members_for_player_council`.
- **Acceptance:** the property-tax effect needs T16 (same wave). Until
  it lands, verify the lever in `city_state` and the KV, and leave the
  tax check for later.
- Use T10's civic functions listed in T10's amendments.
