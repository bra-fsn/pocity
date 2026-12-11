# 32 — Sharing, "challenge a friend" and referrals

**Depends on:** 19, 26, 31.
**Owns:** `web/js/game/share.js` (new), `crates/api/src/routes/share.rs`
(new), the share-card renderer, a migration for `game.referrals`.

Friends challenging friends is the cheapest growth loop. Facebook
Instant Games is not worth it for us (Meta takes 30%, requires its own
payments and blocks external URLs; see
[the research](../../../explanation/research/2026-12-monetization-social.md),
section 3). Plain links that open the live game do the same job on every
platform: Messenger, WhatsApp, Telegram, Discord, email.

## Spec

1. **Share cards:** every shareable thing has a URL with Open Graph and
   Twitter tags and a 1200×630 image: a plot (`/p/<plot_id>`), a city
   (`/c/<city_id>`), a player's place (`/u/<display name id>`), a
   diary day, an achievement. Images are rendered server-side from the
   public snapshot data and cached on S3 (`terra-world/share/...`).
   Links open the game at that spot and skip the landing gate.
2. **Challenges** (the "I challenge you" loop), all built from public,
   checkable game facts:
   - "Beat my street": who earns more rent on their street in 7 days.
   - "Find my place": guess where in the world my home is (the link
     shows a cropped map tile; the game reveals the answer).
   - "Move in next door": the invitee gets a guided onboarding that
     offers homes near the inviter.
   A challenge is a signed link (`/ch/<id>`); accepting it after sign-up
   creates the pairing and both get a toast when it resolves.
3. **Referrals:** the invitee gets a cosmetic welcome item; the inviter
   gets a cosmetic after the invitee plays 3 separate days. **Never
   coins** (no power for invites) and **no reward for the share itself**
   (Meta's policy bans incentivised sharing; reward the invitee's play).
   Cap rewards per inviter per month; reject self-referrals by IP/device
   heuristics.
4. **Share buttons:** the Web Share API on mobile, otherwise copy-link
   plus direct links for WhatsApp, Messenger, Telegram, X and email. No
   third-party share scripts or pixels (privacy, plan 30).

## Acceptance

- Pasting a plot link into Messenger or WhatsApp shows the card image
  and title; opening it lands on the plot.
- A challenge round-trip works between two local accounts.
- A referral reward is granted only after the third play day.
