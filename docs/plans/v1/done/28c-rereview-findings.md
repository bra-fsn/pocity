# 28c — Re-review findings after the terra-db cut-over (Opus, 2026-12-11)

Verified by the reviewer by re-reading the code. Decisions by the
coordinator are marked **Decision**.

1. **Critical — `crates/db/src/ticks.rs` ~799, 849, 913:** `opt_json(None)` binds
   jsonb `'null'`, not SQL NULL; new avatars have SQL NULL `travel`/`training`,
   so `travel is not distinct from 'null'::jsonb` never matches → every
   never-travelled avatar's tick update (city, lon/lat, activity, seniority,
   workplace, wage) is skipped. `avatars::update_travel`/`update_profession`
   also write `'null'`. Fix: bind `Option<Value>` (None → SQL NULL); compare
   normalised (`coalesce(nullif(col,'null'::jsonb), …)`); add a test with a
   fresh avatar. Also normalise existing `'null'` jsonb to SQL NULL in a
   migration if any code path wrote it.
2. **High — `crates/tick/src/ledger.rs` ~108-150 `cap_to_balances`:** trims the
   largest credit in a group, not the credit the capped debit was paying →
   coins move between unrelated players (bid refunds, purchases, staff wages).
3. **High — capping silently forgives debt:** stages update state as if paid in
   full (rent `failed_days = 0`, mortgage balance reduced and `missed_days = 0`,
   arrears paydown clears `arrears_since`, underpaid daily tax records no
   arrears); exploitable by moving the wallet to `deposit:` mid-stage; result
   depends on live balances (non-deterministic retries).
   **Decision (2+3):** remove capping entirely. Each charge item (one payer
   obligation: a rent, a tax, a mortgage payment, a purchase, a wage, a bid
   refund) is posted as its own ledger transaction inside a SAVEPOINT. On
   `insufficient_funds` roll back to the savepoint and record the item as
   failed, and the stage logic applies the failure branch (rent
   `failed_days += 1` → eviction timeline; mortgage `missed_days += 1` →
   default timeline; tax → arrears; purchase → not made; wage from a business
   without funds → business unpaid-wage path per plan 16). Never fail the
   hour for one payer. Decide with a balance read inside the same
   transaction. Deterministic given the DB state at that point.
4. **High — `stages/bank.rs` ~1066 and `lifecycle.rs` `transfer_inner`:** fire
   sale transfers the plot in `save()` before the winner's escrow is posted,
   without re-checking the winner's bid and ignoring `rows_affected` →
   plot handed over unpaid. Fix: settle = lock the winner's bid row FOR UPDATE,
   post the FireSale lines (no capping), then transfer; if the bid is gone or
   under-funded, void it and go to the next bid (or cancel per plan 16).
5. **Medium (contract) — `api/src/onboarding.rs` ~142 with
   `ledger::starter_grant_key`:** the grant is once per account ever, but
   game-design §Fresh start and plan 11 grant again after a fresh start.
   Fix: key on (account, fresh_start_at) (or a fresh-start counter);
   `reset_onboarding` still replays the original.
6. **Medium — tick vs api deadlocks:** the tick holds player balance locks from
   its first posting stage until commit, then locks avatars/holdings; the api
   locks avatar/holding first, then balances. **Decision:** keep a single
   order where feasible (domain rows before balances: in the tick, do each
   item's compare-and-set write before its ledger post), and make both sides
   robust: api retries on `40P01`/`55P03` (extend `market_tx!` and the other
   tx wrappers), sets `lock_timeout` (e.g. 3 s); the tick sets a
   `lock_timeout` per statement and treats a timeout on one item as "skip
   this item this hour, retry next hour" only for idempotent-by-key items —
   otherwise retries the hour. Add a metric for both.
7. **Medium — `stages/bank.rs` ~1000-1003 and the `write_*_change` calls:**
   ledger lines are queued before the compare-and-set; when it is skipped the
   money still moves (mortgage repaid mid-hour still charged, tenant who left
   still pays, seller pays tax on a sold plot). Fix: CAS first, post only if
   it succeeded (falls out of decision 3's per-item posting).
8. **Medium — `api/src/middleware/idempotency.rs` ~24, `db/src/idempotency.rs`
   begin/finish:** stale claims are taken over after 120 s even if the first
   attempt is still running (non-ledger handlers run twice; last `finish`
   wins); a 5xx after commit releases the claim and the retry gets a
   misleading error. Fix: an attempt token in the claim, `finish`/`abandon`
   conditioned on it; takeover only when the owner is gone (session-level
   advisory lock held for the attempt) — not by age; if the handler's
   transaction committed, never release the claim (store the success
   response even if the view render fails, or render the view inside the
   same transaction).
9. **Low — `ticks.rs` ~188 `mark_done`:** no owner/`status='running'` check;
   `claim_lost` only checked between stages → a taken-over run can still
   commit (non-ledger deltas applied twice). Fix: run token in the WHERE, and
   check the claim right before commit.
10. **Low — `api/market.rs` ~69 / `carry_on`:** `FOR UPDATE OF b` doesn't block
    a concurrently inserted bid; escrow read later. Fix: lock the `escrow:`
    balance row first.
11. **Low — `onboarding.rs` ~340, 373:** fresh start restores `session_ver`
    read outside the tx → can undo a concurrent force-logout. Fix: let
    `lifecycle::fresh_start` take a `bump_session: bool` and skip the bump for
    self-service.
12. **Low — lock order fresh start/admin release (holding → auction) vs tick
    `load_auctions` (auction → holding):** transient deadlock. Fix: same order
    everywhere (holding → auction).
13. **Low — strict registry category decoding:** a category added in
    `config/businesses.yaml` without a code change fails whole queries. Fix:
    unknown → None, counted in a metric.

## Resolution (2026-12-11)

All 13 items are fixed; the tests named below run against the scratch
database (`terra_test`).

| # | What changed | Test |
|---|---|---|
| 1 | `opt_json(None)` binds SQL NULL; the compare-and-set uses `nullif(col, 'null'::jsonb)`; a migration normalises existing `'null'` and adds check constraints | `db/tests/lifecycle.rs::a_fresh_avatars_tick_update_applies_and_none_is_sql_null` |
| 2, 3 | `cap_to_balances` is gone. Per-item posting (see "Charge model" in plan 16): domain row first, one ledger transaction per item, a short wallet takes the failure branch. Bid refunds are keyed per auction and bidder | `live_races.rs`: `a_bid_refund_that_cannot_be_paid_does_not_touch_the_other_refunds`, `unpaid_rent_counts_failed_days_and_evicts_on_schedule`, `a_wallet_moved_to_deposit_mid_stage_forgives_nothing`, `a_partial_mortgage_payment_misses_the_day_and_underpaid_tax_goes_to_arrears`, `a_batched_group_that_overdraws_fails_and_nothing_is_trimmed` |
| 4 | Fire sale: lock the winner's bid, post the sale, post the refunds, then transfer; the transfer checks that the auction was open on the plot | `live_races.rs`: `a_fire_sale_whose_winner_is_gone_goes_to_the_next_bid`, `a_fire_sale_whose_every_bid_is_gone_hands_the_plot_to_nobody`, `a_winning_escrow_drawn_down_mid_stage_voids_that_bid` |
| 5 | `starter_grant_key(account, fresh_start_at)`; a reset leaves `fresh_start_at` alone | `api/src/tests.rs::a_fresh_start_gets_a_new_grant_so_the_next_onboarding_can_rent`, `onboarding_with_buy_works_and_a_reset_mints_no_second_grant`, `db/tests/lifecycle.rs::the_starter_grant_key_follows_the_fresh_start_not_the_reset` |
| 6 | Domain rows before balances in the tick; `55P03` joins `40P01` as `DbError::Conflict`; api transactions run with a 3 s `lock_timeout`, the tick with 5 s; the idempotency layer re-runs a request after a database conflict (three tries); the tick skips a purchase on a conflict and retries the hour otherwise; metrics `terra_api_conflict_retries_total`, `terra_tick_item_conflict_total`, `terra_tick_stage_replays_total` | `middleware/idempotency.rs` tests (`a_deadlock_is_retried_until_the_request_goes_through` and two more), `db error::tests` |
| 7 | A charge is posted only after its row's compare-and-set matched (a no-op write verifies a row that did not change) | `live_races.rs`: `rent_is_not_charged_when_the_tenant_left_after_the_stage_loaded`, `a_mortgage_repaid_mid_hour_is_not_charged`, `property_tax_is_not_charged_to_a_seller_after_the_plot_was_sold` |
| 8 | Attempt token on the claim; `finish` and `abandon` need it; takeover only when the owner's session advisory lock is free; a 5xx after a ledger commit stores a plain success instead of releasing the claim | `db/tests/lifecycle.rs::idempotency_takeover_needs_a_dead_owner_and_finish_needs_the_token`, `the_commit_watch_sees_only_commits_that_posted_to_the_ledger`, `idempotency.rs::a_committed_request_with_a_failing_view_stores_a_success` |
| 9 | `tick_runs.run_token`; heartbeat, `mark_done` and `mark_failed` need it; the claim is checked right before commit | `live_races.rs::claim_heartbeat_keeps_a_running_hour_from_being_taken_over` |
| 10 | `carry_on` locks the escrow balance row first (`game.lock_balances`, a definer function); bid rows are no longer locked there | `api/src/market/http_tests.rs::carry_on_waits_for_a_concurrent_bid_and_keeps_its_escrow` |
| 11 | `FreshStartOptions::bump_session`; a self-service fresh start passes false and writes nothing back | `db/tests/lifecycle.rs::a_self_service_fresh_start_leaves_session_ver_alone`, `a_force_logout_during_a_fresh_start_sticks` |
| 12 | The tick's `load_auctions` and the api's bid lock take holding, then auction | covered by the race tests above (no deadlock) |
| 13 | An unknown registry category reads as none and is counted (`terra_registry_unknown_category_total`) | `db encode::tests::an_unknown_registry_category_reads_as_none_and_is_counted` |
