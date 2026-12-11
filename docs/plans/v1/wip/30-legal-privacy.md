# 30 — Legal: privacy, consent, terms and attributions

**Depends on:** 11, 19, 26.
**Owns:** `web/legal/**` (new), the consent and footer hooks in
`web/index.html` and `web/business/index.html`, `crates/api/src/routes/privacy.rs`
(new), `docs/explanation/legal.md` (new).

The operator is EU-based and the game is global, so GDPR (and the
ePrivacy rules on cookies) is the baseline; it also covers most of
CCPA/CPRA and UK GDPR. **Texts must be reviewed by a lawyer before
launch**; this plan builds the mechanics and first drafts.

## Spec

1. **Data inventory** (`docs/explanation/legal.md`): every personal
   data item (email, IP for `/geo` and rate limits, session cookie,
   display name, avatar position, ledger history, notifications,
   admin audit, logs in Loki, metrics), its purpose, legal basis,
   retention and processor. Logs must not contain emails or full IPs
   (check Alloy pipelines; truncate IPs).
2. **Cookies and storage:** today only strictly necessary items exist
   (session cookie, CSRF, the `terra.gate` and language choices in
   localStorage). These need **no consent banner**, only a cookie notice
   in the privacy policy. Add a consent banner **only** when an optional
   tracker arrives; when it does: opt-in, reject as easy as accept, no
   pre-ticked boxes, stored choice, withdrawable from the footer. Keep
   the gate's funnel counter anonymous and aggregate so it stays
   exempt.
3. **Pages** (static, in all 7 locales, linked from the gate, the
   settings popover, the business page and every email):
   - Privacy policy (controller, contact, the data inventory, rights,
     transfers, retention, processors: hosting, email provider,
     payment provider later, social login providers later).
   - Terms of service: coins and items have **no monetary value**, no
     trading for real money, no cash-out; account suspension; content
     rules (the name builder means no user free text); liability.
   - Business terms (Landmarks): verification, content rules, takedown,
     cancellation (paid extras stop; the place stays verified with its
     real name; data kept 90 days; issued offer codes stay valid until
     they expire).
   - Imprint / legal notice (required in DE/AT/HU).
   - Attributions: © OpenStreetMap contributors (ODbL, on the map
     itself, always visible), OpenMapTiles, Natural Earth, NOAA GFS,
     DB-IP (CC BY 4.0), World Bank, ILOSTAT, Eurostat, GDACS, USGS,
     NASA FIRMS, Terrarium/Mapzen elevation sources, fonts.
4. **Data subject rights in the product:**
   - `GET /api/v1/me/export`: a JSON download of everything about the
     account (account, avatar, holdings, rentals, businesses, ledger
     lines, notifications, diary).
   - `DELETE /api/v1/me` with a confirmation step: uses the admin
     erase path (fresh start, anonymise email and name, keep ledger rows
     by account ID only, which is a legitimate interest for financial
     integrity; say so in the policy).
   - Both are in the settings popover.
5. **Age:** terms say 16+ (or the local digital-consent age); no
   targeting of children. Revisit before any education licence.
6. **Email:** magic-link mail is transactional (no consent needed);
   any newsletter or "notify me when the portal opens" needs a separate
   opt-in with an unsubscribe link and a stored proof of consent.
7. **Payments (when plan 33 lands):** VAT on digital services by the
   buyer's country (use a merchant of record or Stripe Tax), the EU
   14-day withdrawal right and its waiver for immediate digital
   delivery, subscription cancellation as easy as sign-up.
8. **Records:** a record of processing activities and processor DPAs
   (hosting, email, payments) listed in `docs/explanation/legal.md`.

## Acceptance

- The OSM attribution is visible on the map at all zoom levels.
- Export returns the full account JSON; delete erases and logs the user
  out; both have tests.
- No email or full IP appears in Loki for a full onboarding run.
- The policy, terms, business terms, imprint and attributions pages
  exist in all 7 locales, and `node tools/i18n-check.mjs` passes.
