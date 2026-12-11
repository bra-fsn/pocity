# 31 — Sign in with Google, Facebook and Apple

**Depends on:** 11, 30 (the privacy policy and the deletion flow are
provider requirements).
**Owns:** `crates/api/src/auth/oidc/**` (new), a migration adding
`game.account_identities`, the sign-in modal in `web/js/game/hud.js`
and the business page, `docs/how-to-guides/social-login.md` (new).

Today sign-in is the email magic link only. Social login lowers the
sign-up barrier, especially on mobile. Setup details and sources are in
[docs/explanation/research/2026-12-monetization-social.md](../../../explanation/research/2026-12-monetization-social.md),
section 4.

## Spec

1. **Flow:** server-side Authorization Code with PKCE, `state` and
   `nonce`; the api exchanges the code and verifies the ID token (JWKS
   signature, `iss`, `aud`, `exp`, `nonce`). Crates: `openidconnect`
   (or `oauth2` plus `jsonwebtoken`). Routes:
   `GET /api/v1/auth/{provider}/start?next=` and
   `GET|POST /api/v1/auth/{provider}/callback` (Apple POSTs,
   `response_mode=form_post`). Same session cookie and `next`
   allowlist as the magic link.
2. **Identity model:** `game.account_identities(provider, subject,
   account_id, email_hint, created_at)`, unique on (provider, subject).
   The stable key is the provider's `sub`; email is only a hint
   (Facebook and Apple may omit it or use a relay address). A new
   identity whose verified email matches an existing account is linked
   only after that account signs in once by magic link (no silent
   takeover). Linking and unlinking live in settings.
3. **Providers, in this order:**
   - **Google:** free; scopes `openid email profile`; no verification
     needed for basic scopes; brand verification for the logo on the
     consent screen.
   - **Facebook:** free; `public_profile` and `email` need no App
     Review, but the app must be Live; requires a privacy policy URL
     and a **data deletion callback** (`POST /api/v1/auth/facebook/deletion`,
     signed request, returns `{url, confirmation_code}`; it runs the
     erase path).
   - **Apple:** $99 a year developer programme (an organisation needs a
     D-U-N-S number); App ID plus Services ID; domain verification file
     at `/.well-known/apple-developer-domain-association.txt`; a `.p8`
     key that signs a short-lived ES256 client secret; name and email
     arrive only on the first authorisation; register the sending domain
     for the private relay.
4. **Config:** per-provider client ID and secret (or key) as secrets;
   a provider without config is hidden in the UI.
5. **How-to guide** (`docs/how-to-guides/social-login.md`): the console
   steps for each provider, the redirect URLs for local
   (`http://localhost:8091`) and production, and where each secret goes.

## Acceptance

- Each provider signs a new player in, and a second sign-in reaches the
  same account; unit tests cover the token checks with a local JWKS.
- Facebook's deletion callback erases the account and returns a status
  URL.
- The magic link keeps working; with no provider configured, the UI
  looks as it does today.
