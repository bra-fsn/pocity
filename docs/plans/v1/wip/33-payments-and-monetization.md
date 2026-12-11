# 33 — Payments and the first paid products

**Depends on:** 30 (terms, VAT, withdrawal rules), 31.
**Owns:** `crates/billing/**` (new service), a migration for
`billing.*`, `web/js/game/panels/shop.js` (new).

Principle: **never sell power** (game-design.md, Monetization). The
ranked ideas and benchmarks are in
[the research](../../../explanation/research/2026-12-monetization-social.md),
sections 1 and 2.

## Spec (first release)

1. **Payment provider:** Stripe Checkout and the Customer Portal (or a
   merchant of record such as Paddle, to offload VAT; decide in a short
   spike). Webhooks go to the billing service, which writes
   `billing.subscriptions` and `billing.entitlements`; the game reads
   entitlements only. No card data touches our servers.
2. **Products:**
   - **Citizen+** monthly and **annual** (2 months free), and a
     **family** plan (up to 4 accounts). Benefits as in game-design.md.
   - **Supporter pack:** one-off, a founder badge plus a cosmetic set,
     clearly "to support development".
   - **Gifting:** buy Citizen+ or a cosmetic for another player by
     display name.
   - **Cosmetic season:** a seasonal collection tied to real holidays
     per country; free and paid tracks with cosmetics only; no loot
     boxes, no timers that pressure purchases.
3. **Landmarks billing:** Plus and Pro per location, monthly or annual;
   cancellation from the portal; on cancel only the paid extras stop.
   Also test **pay per redemption** as an alternative to Plus.
4. **Entitlements** are checked by the api and shown in the client; the
   ledger is never touched by real money.

## Later (separate plans)

Printable city posters, group "city hall" hosting, event tickets,
tourism-board events, school licences.

## Acceptance

Test-mode purchases of each product grant and revoke the entitlement
through webhooks; refunds revoke it; nothing in the coin ledger changes.
