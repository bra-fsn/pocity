# 28b — Review findings: api and tick (Opus review, 2026-12-11)

Companion to plans 27 and 28; verified by the reviewer by re-reading the
code paths. Line numbers are approximate.

## Critical
1. **Escrow can be pulled from under open bids → city tick stalls forever.**
   `crates/api/src/onboarding.rs` `carry_on` moves the whole `escrow:` balance
   to the wallet, `fresh_start` burns it; `game.bids` rows stay. At settlement
   `tick/src/stages/auctions.rs` debits `Escrow(winner)` → insufficient funds →
   the city-hour fails on every retry and `previous_blocks` holds back every
   later hour. `fresh_start` also deletes a bankrupt holding with an open fire
   sale; `settle` returns early → other bidders' escrow locked forever.
   Fix: carry_on releases only escrow above the sum of open bids (lock bids);
   fresh_start cancels and refunds the account's bids (use
   `terra_db::lifecycle::fresh_start`, which already does); the tick voids an
   under-funded bid instead of failing the hour; settle on a missing holding
   refunds all bids.
2. **Client Idempotency-Key is used raw as the global ledger `idem_key`,
   shared with the tick's predictable UUIDv5 keys** (`api/src/market/live.rs`
   ~252-289, `tick/src/idem.rs:25`, contract api.md:21). An attacker can
   pre-claim the tick's rent/tax key (`post_tx` then returns the attacker's tx
   and moves no money) or force `idem_kind_mismatch` (city-hour fails
   forever); two accounts sharing a key collide. Fix: everywhere in the api,
   ledger key = `uuid_v5(API_NS, account_id ‖ client_key ‖ leg)`
   (`terra_db::ledger::derive_key`); the tick keeps its own namespace.

## High
3. **Concurrent same-key requests change state without paying.** `posted()`
   runs before `load()` takes `holding FOR UPDATE` (market/flow.rs ~46, 424,
   731, 800); `store/ledger.rs:37` ignores `inserted` from `post_tx_ex`.
   Upgrade gives free floors; place_bid stores an unescrowed bigger amount;
   NPC rent creates a second unpaid rental. Fix: use `post_tx_ex`; when
   `inserted=false` roll back and return the replay; re-check after the lock.
4. **The tick overwrites API changes made during a city-hour.** Rows are
   loaded without locks at job/stage start and written back in full
   (`tick/src/stages/bank.rs` ~979-1015, 1060-1090, 1172-1190;
   `tick/src/store.rs:701-726` `write_avatar` writes every column;
   `finalize.rs:21`; `needs.rs:25` marks every avatar dirty). A mid-hour P2P
   sale reverts ownership; paid travel/training reset to NULL; repairs undone;
   hires undone; rent housing reverted. Fix (preferred over a long city lock,
   which would block the api for the whole hour): write only changed columns
   as deltas or compare-and-set (`… WHERE owner = $expected`), re-read and
   skip/redo the row on conflict; keep the tick's write set minimal.
5. **Deposit interest is paid once per city the account touches**
   (`bank.rs` ~1428-1440 `load_deposits`, `pay_interest` ~63-91; key includes
   the city). Fix: pay in exactly one city (the avatar's) or a global stage.

## Medium
6. **Stale balances in the tick:** wallets loaded once per job
   (`job.rs:116`), stages decide with `can_debit` on the snapshot; a mid-hour
   spend makes `post_tx` raise and the whole hour fail (a player can do it on
   purpose). The published `player.<id>.state` wallet can overwrite a newer
   one. Fix: decide with a balance read in the same transaction at debit time
   (or treat insufficient funds per item as a skipped/failed charge, never a
   failed hour); publish the balance read after commit.
7. **Daily work at local 00 breaks on DST at midnight** (`job.rs:183`,
   `rent.rs:34`, `tax.rs:38`, `bank.rs:57`, `bankruptcy.rs:39`,
   `npc_market.rs:33`): double charge where midnight repeats, skipped day
   where it is skipped. Fix: run daily work once per (city, local_date), on
   the first hour whose local date is new; key it by the date.
8. **P2P sale leaves the seller's businesses on the buyer's plot**
   (`market/flow.rs` ~271-343 `buy_listing`; `business/logic.rs:327` checks
   `biz.owner` not the plot owner). Tick fire-sale `settle`
   (`auctions.rs:121`) leaves the former owner's rentals, mortgage and home.
   Fix: both use `terra_db::lifecycle::transfer_plot`.
9. **Travel and training can charge twice** (`avatar/logic.rs` ~481-560): no
   `posted()` check, no avatar row lock. Fix: lock the avatar row, check state
   after the lock.
10. **The idempotency middleware doesn't bind a key to its request**
    (`middleware/idempotency.rs` ~36-50; `ON CONFLICT (key)` in
    `store/accounts.rs:397`): endpoint not compared, body not hashed, no
    in-progress marker. Fix: key on (account, key); insert a pending row
    first; 422 on endpoint or body-hash mismatch (use
    `terra_db::idempotency`, which now checks the endpoint).
11. **Waiting jobs burn their delivery budget:** `worker.rs:150` naks
    WaitPrevious/Busy, counted against max_deliver 5 → Termed during
    catch-up. Fix: don't count waits (long nak delay without counting, or
    republish).

## Low
12. A city-hour longer than 10 minutes can run twice: `store.rs:1076` treats
    runs as stale after 10 min and nothing refreshes `tick_runs.started_at`.
    Heartbeat it.
13. The scheduler can have two leaders: the lock is renewed only between
    iterations (`scheduler.rs:50`); a long enqueue exceeds the 60 s TTL. Renew
    in a background task; stop work when renewal fails.
14. Non-determinism: `routine_spending.rs` ~447, 657 `Utc::now()`,
    `civic.rs:910` `Uuid::now_v7()`. Use the hour's time and UUIDv5.
15. `civic/mod.rs:236` `vote` doesn't check `closes_at`; a bankrupt former
    owner may bid on their own fire sale — decision: forbid it (they can
    clear arrears instead).
