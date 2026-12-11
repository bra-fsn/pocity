# 12 — API: market, auctions, rentals, holdings and bank

**Wave:** 4.
**Depends on:** T11.
**Owns:** `crates/api/src/routes/market.rs` and `crates/api/src/market/**`.
Both stubs come from T11. Keep the stub service signatures.

## Goal

Every way a player acquires, uses and gives up property:
- buy from the NPC market, or sell back to it;
- P2P listings;
- bid in auctions (fire sales and city auctions);
- rent a home, or be a landlord;
- upgrade, repair and insure;
- mortgages and deposits.

Every coin moves through the ledger with the request's idempotency key.

## Read first

- [contracts/api.md](../../../reference/contracts/api.md), the Market and property section;
- [contracts/domain.md](../../../reference/contracts/domain.md);
- `terra-core::economy` (T09): `value`, `npc`, `bank` and `tax`;
- `terra-db` (T10): `holdings`, `market`, `rentals`, `bank` and
  `ledger`;
- the "Coins", "Housing", "Banks" and "Taxes, bankruptcy and abandoned
  property" sections of [docs/explanation/game-design.md](../../../explanation/game-design.md).

## Spec

Every handler runs inside **one database transaction**: `db.tx()`, then
work, then commit, retried on `Conflict` up to 3 times.

| Endpoint | Rules |
|---|---|
| `GET /market/quote/{plot_id}` | `economy::value::quote` with the plot facts, city facts and latest reality, plus the mortgage offer. A civic plot returns `public_building` |
| `POST /market/buy` | **Must be NPC-owned:** no holdings row, not civic, not landmark. The buy quote must be at most `max_price`, or `price_changed`. Payment: with `mortgage:true`, a down payment of `price − principal` from the wallet, and the principal disbursed from `system:mint` straight to `system:burn` (the NPC seller), all in **one** balanced ledger transaction, plus a `game.mortgages` row. Otherwise `player → system:burn` with kind `plot_buy_npc`. Then `holdings::insert_from_registry`. If the plot has an NPC business POI, it **stays NPC-run** until the owner opens a business (T13). Publish `city.<id>.event {kind:"plot_sold"}` |
| `POST /market/sell-back` | **Must be the owner:** status `owned`, no open auction, not the avatar's home (or else they become homeless: require `confirm_homeless: true` in the body). Price: the `sell_back` quote, with the quick-resale rule. Repay any mortgage first, from the proceeds. `system:mint → player`, kind `plot_sell_npc`. Delete the holding, end its rentals and close its businesses |
| `POST /market/listings` | **Owner only.** The ask must be within the `p2p_band` of the value |
| `DELETE /market/listings/{plot_id}` | Owner only |
| `POST /market/listings/{plot_id}/buy` | The ask must be at most `max_price`, and the buyer must not be the seller. The buyer pays `ask + transfer_tax`; the seller gets the ask; the treasury gets the tax: one transaction with three lines, kinds `plot_p2p` and `transfer_tax` in `meta`. Ownership transfers, and the listing is deleted. Any mortgage of the seller is repaid from the seller's proceeds, and if the proceeds don't cover it, the sale fails with `insufficient_funds` for the seller, which returns a 409 with `params.party:"seller"` |
| `GET /auctions?bbox=` | Open auctions in the bbox, with their top bids |
| `POST /auctions/{id}/bids` | The auction must be open and not ended. The amount must be at least `min_bid`, and above the current top bid by at least 1% (or 1 coin, whichever is larger), or `bid_too_low`. Escrow: `player → escrow:<bidder>`, kind `bid_escrow`. If the bidder already had a bid, refund the old amount in the same transaction (`escrow → player`, `bid_refund`). Upsert the bid. Notify the previous top bidder (`outbid`). Auctions are **settled by the tick** (T16), not here |
| `GET /rentals/search` | When the bbox diagonal is over 3 km, return `clusters` from `rentals::cluster_in_bbox` plus the NPC vacancies. **NPC vacancies are computed:** for residential and mixed buildings in the bbox (cap 5,000), `npc_plot_state.vacant`, grouped into the same grid cells. Otherwise return `items`, listed rentals plus up to 200 NPC vacancies, ordered by rent. `near_work`: sort by distance to the workplace |
| `POST /rentals/rent` | **Avatar in the same city as the plot** (`not_in_city` otherwise); not homeless-restricted. For an NPC vacancy (no `rental_id`), create a `rentals` row (`landlord = null`, `rent_per_day` = the NPC rent) and occupy it. End the previous rental. Set housing to renter, `home_plot_id`, and the avatar location. **The first day's rent is paid now** (to `system:burn` for an NPC landlord, to the landlord's wallet for a player), with kind `rent`. After that the tick charges daily |
| `POST /rentals/vacate` | End the rental; housing becomes homeless |
| `POST /rentals/list` | The owner lists an owned plot that isn't their home. The rent must be within ±50% of the computed market rent |
| `DELETE /rentals/{id}` | Only while vacant |
| `POST /holdings/{plot_id}/upgrade` | Kinds: `condition` (to 1.0; cost = value × (1 − condition) × `economy.upgrade.condition_cost_ratio`), `style` (a preset ID from `economy.styles`), `floor` (+1 floor; cost = value / max(1, levels) × `economy.upgrade.floor_cost_mult`; allowed while `floors_added < economy.upgrade.default_floor_cap`). The cost is burned (`upgrade`) |
| `POST /holdings/{plot_id}/repair` | Cost = `economy::hazard::repair_cost(value, damage)`, or 0 if insured (insured repairs are done by the tick). Burned, kind `repair` |
| `POST /holdings/{plot_id}/insurance` | Toggles the insurance. The premium is charged daily by the tick |
| `POST /bank/deposit`, `/withdraw` | Moves money between `player:` and the deposit (`deposits.amount`), with the ledger lines `player:<id> → deposit:<id>` (`deposit`) and `deposit:<id> → player:<id>` (`withdrawal`). The ledger account is the source of truth; `deposits.amount` mirrors it for the interest calculation. Interest is minted into `deposit:<id>` by the tick |

`rent_home` and `buy_plot` (called by onboarding) share the code paths
above.

**Every response** returns the updated `Plot` (or `Me` / wallet) through
`views`. Publish `player.<id>.state` after every successful mutation, and
a `city.<id>.event` for public changes (sold, listed, rented out).

## Tests

Integration tests (`#[ignore]`, against the compose DB and registry):
- buy, then sell back immediately: 75% back;
- buy with a mortgage: the mortgage row and balances are right;
- buy a P2P listing: three ledger lines and the transfer tax in the
  treasury;
- a bid, an outbid and a re-bid: escrow balances are right, and refunds
  happen;
- rent an NPC vacancy: a rental is created and the first day is paid;
- an insufficient-funds path for each endpoint;
- idempotent replay of `buy`: no double charge.

## Acceptance

Through the real UI or `curl`, a fresh player in Budapest can:
1. search rentals;
2. rent a flat (wallet decreases by one day's rent);
3. buy a small building with a mortgage;
4. list it for rent;
5. place a bid on an auction (create one manually with `psql` for the
   test).

Every coin movement appears in `ledger_entries` and balances. The coin
supply only changes by NPC purchases and sales.

## Review amendments (binding; they override anything above)

- **Rentals are per unit** (domain.md "Rental units"):
  - search returns units;
  - `rent` takes `{plot_id, rental_id?}`, and for an NPC vacancy picks
    the lowest free `unit_no`;
  - `list` lists N units, with the rent band from `housing.rental_band`.
- **Bids:** the minimum increment comes from `economy.auction`.
- **Upgrades:** a `floor` upgrade requires `buildable`, or returns
  `not_buildable`.
- **Sell-back** of the home without `confirm_homeless` returns
  `would_be_homeless`.
- **Deposits:** use the `deposit:` ledger account (see the deposit row
  above).
- **New endpoints** are yours: `GET /holdings`, `GET /rentals/mine`,
  `GET /bank/mortgages`, `GET /market/buyable`.
- `rent_home` and `buy_plot` take the extra `onboarding: bool` parameter
  (see T11's amendments).

- Every mutation on a frozen plot returns `409 plot_frozen`.
