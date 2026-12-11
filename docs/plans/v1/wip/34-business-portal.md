# 34 — The business portal (Landmarks)

**Depends on:** 26 (business page), 30 (business terms), 31, 33.
**Owns:** `web/business/portal/**` (new), `crates/api/src/routes/landmarks.rs`
(new), a migration for `game.landmarks`.

Lives at `business.terrastead.world` (locally `/business/portal/`).
Product details: [docs/explanation/business-landmarks.md](../../../explanation/business-landmarks.md).

## Spec

1. **Find and claim:** search or pick the place on a small map; claim
   it with the shared account (magic link or social login).
2. **Verify** by one of: an email at the website's domain, a phone call
   to the listed number, a postcard with a code, or a business-registry
   document. Verification state is reviewed in the admin dashboard
   (plan 25 gets a "Landmarks" area).
3. **Edit:** name, hours, category, website; sign template and colours;
   logo upload (moderated before it goes live; the only upload in the
   product); offers with redeemable codes.
4. **Stats:** aggregate weekly views, avatar visits and redemptions, no
   personal data.
5. **Billing:** Plus and Pro from plan 33.
6. **On cancel:** paid extras stop; the place stays Verified with its
   real name and protection; data kept 90 days; issued codes valid
   until they expire. **Never** revert to a machine-generated name.

## Acceptance

A business can claim, verify (by email domain, locally via Mailpit),
edit, subscribe in test mode, see the Landmark in the game, cancel, and
keep its verified place.
