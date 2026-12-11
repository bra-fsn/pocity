# 13 — API: businesses, avatar and the bond

**Wave:** 4.
**Depends on:** T11.
**Owns:**
- `crates/api/src/routes/business.rs` and `crates/api/src/routes/avatar.rs`;
- `crates/api/src/business/**` and `crates/api/src/avatar/**`.

Stubs come from T11.

## Goal

The player's two levers on the living world:
- **running a business**: the one-screen model;
- **caring for their avatar**: the daily choices, nudges, travel,
  training and reading the diary, places, passport and friends.

The hourly simulation itself is the tick's job (T15/T16). Here you
validate intents and expose state.

## Read first

- [contracts/api.md](../../../reference/contracts/api.md): the Business, and Avatar and
  bond sections;
- `terra-core::economy`: `business`, `routine`, `travel`, `bond` and
  `wages`;
- `terra-db`: `businesses`, `avatars`, `bond` and `notifications`;
- the "Running a business", "Avatars", "The bond", "Careers" and
  "Location and travel" sections of
  [docs/explanation/game-design.md](../../../explanation/game-design.md).

## Spec: businesses

| Endpoint | Rules |
|---|---|
| `POST /business` | The player must own the plot (status `owned`) and must not be homeless (`homeless_restriction`, from config `housing.homeless.can_run_business`). The plot must not be `residential` unless its kind is `mixed`. Zoning must allow the category (`city_state.zoning`; empty means everything allowed). The plot must have no open business. `name_parts` are validated against `names.yaml`. **Takeover:** if the plot has a registry POI of that category, set `origin_poi_id`, so that NPC competitor disappears from the demand pool from now on. Initial quality comes from `economy::business::quality`. Default settings: standard, day, `staff = 1` |
| `GET /business/{id}` | Public fields for anyone; `today`, `series_30d` and `hint_*` for the owner only. `today` sums `business_hourly` for the current local day. The hint comes from `economy::business::hint`. `regulars` counts familiarity rows at level regular or above for this `business_id` |
| `PATCH /business/{id}` | Owner only. Validate the enums. `staff` must be between 1 and the capacity cap (`economy::business::capacity` × `staff_cap_per_m2`). The change applies from the next tick hour, and the response says so with `effective_from` |
| `POST /business/{id}/close` | Owner only. The status becomes closed. A taken-over NPC POI becomes active again in demand (the tick reads `origin_poi_id` of **open** businesses only) |
| `POST /business/{id}/hire` | Owner only. The target must exist, be onboarded and in the same city, and have no player employer. The wage must be at least the local minimum (`economy::wages::min_wage`). Set the target avatar's `workplace_business_id` and `wage_override`, and notify the target |

## Spec: avatar and bond

| Endpoint | Rules |
|---|---|
| `GET /avatar` | `views::avatar_view`, with `mood` from `economy::needs::mood` |
| `POST /avatar/nudge` | The `place_id` (a POI or `business_id`) must be within the current city and within 5 km. Set `activity = {kind:"nudge", place_id, until: now + walking time at 5 km/h, at least 15 min}`. The tick resolves the visit: the spend and the familiarity. At most `bond.nudges_per_day` nudges per local day |
| `POST /avatar/travel/quote` | `economy::travel::quote` from the avatar location to the target city's centre |
| `POST /avatar/travel` | Not already travelling. Pay the fare (`travel_fare`, burned). Set `travel = {from, to, to_city, mode, depart, arrive}`. The tick moves the avatar and fires `arrived` |
| `POST /avatar/training` | The profession exists and is not the current one. Find the nearest civic POI of kind school, college or university, depending on the profession's education tier. The fee is `training_days × fee_coins_per_day` (`education_fee`, burned, paid up front). Set `training = {profession, school_poi, until}` |
| `PATCH /avatar` | Hobbies (max 3, valid enum values) and `daily_budget` (0 up to 50% of the current daily wage × 8) |
| `GET /avatar/choices` | Get or create today's options for both slots. Create them with `economy::routine::daily_choice_options`, over candidate places near the workplace (morning) or the home (evening), within 2 km, from registry POIs plus open player businesses. Each option has `{id, kind, name, category, distance_m}`. Player businesses are named from their name parts |
| `POST /avatar/choices/{slot}` | The option must be among today's options, and the slot not yet chosen. Store the choice; the tick uses it at that slot's hour. Nudge the traits immediately: `trait_step` towards the option's category affinity, with the mapping in config `bond.trait_affinity` |
| `GET /avatar/diary?days=` | Raw facts per day, max 30 days. The client renders the text |
| `GET /avatar/places` | Familiarity rows joined with POI or business names, ordered by visits |
| `GET /avatar/passport?city_id=` | Stamps, the total from `bond.passport.stamps`, and the completion |
| `GET /avatar/friends` | Friendships of level ≥ 1, with display names |

All mutations publish `player.<id>.state {avatar}`.

## Tests

Integration tests (`#[ignore]`):
- open a business on an owned commercial plot, which takes over a POI;
- `PATCH` with staff over the cap returns a validation error;
- a homeless player is restricted;
- choices are idempotent per day: two GETs return the same options;
- choosing twice returns an error;
- travel deducts the fare and sets the arrival time;
- training deducts the fee.

## Acceptance

In the running stack, a player who owns a café plot can:
- open "Sunny Bear Café";
- change its settings;
- see a 30-day series, empty at first;
- get today's lunch options;
- choose one;
- start a training;
- book a train to Pilisvörösvár, with the arrival time matching the
  speed-up.

All of this works through `curl` and is checked in the response JSON.

## Review amendments (binding; they override anything above)

- **Hiring** is auto-accepted, and the target gets a `hired`
  notification. Also implement `POST /business/{id}/fire` and
  `POST /avatar/quit`.
- **Hired players count as staff:** the NPC staff cost in T16 is computed
  as `staff − hired players`. `PATCH` staff must be at least the number
  of hired players.
- **Radii and limits come from config `bond.*`:** `nudge_radius_m`,
  `choice_radius_m`, `max_hobbies` and `budget`.
- **The nudge count** uses `avatars.nudges_today`, reset per local day.
- **Choices** include `familiarity`, `lon` and `lat`.
- **The `PATCH` response** includes `effective_from`.

- Business mutations on a frozen plot return `409 plot_frozen`.
