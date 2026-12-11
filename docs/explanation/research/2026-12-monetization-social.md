# Terrastead: monetization, B2B, social reach, login, Landmarks retention

Research date: 2026-12-11. Method: web search with one-pass reading of
snippets and a few fetched pages; no deep verification. Items marked
**[unverified]** come from secondary sources, old data, or a single
snippet. Prices and platform rules change often: re-check before building.

Principles taken as fixed: never sell power, privacy-friendly, web first,
no cash-out, no overlay ads (see `docs/explanation/game-design.md` "Monetization" and
`docs/explanation/business-landmarks.md`).

---

## 1. More player monetization that does not sell power

### What the comparables show

- **Conversion benchmarks are low and fuzzy.** Secondary aggregators put
  the share of mobile-game users who ever make an in-app purchase at
  roughly 0.8% to 3%, with D90 IAP ARPPU around $7 to $10
  [unverified; time windows differ]. Sources:
  <https://gitnux.org/mobile-games-statistics/>,
  <https://blog.playio.co/arppu-mobile-games>. Plan on 1 to 3% paying at
  launch; do not plan on Duolingo-like numbers.
- **Duolingo** is the best subscription benchmark for a free-to-play
  habit product: 11.5M paid subscribers, 9.0% of trailing-twelve-month
  MAU in Q3 2025, family plan 29% of subscribers. Source:
  <https://www.sec.gov/Archives/edgar/data/1562088/000162828025049514/q3fy25duolingo9-30x25share.htm>.
  It benefits from a strong daily streak and a very large free funnel.
  Take the shape (family plan, annual discount) rather than the rate.
- **Pokémon GO:** more than $1B revenue in 2025 per Scopely; about $9.1B
  lifetime app-store spend; roughly 20M weekly players in early 2025.
  Revenue mixes tickets, a web store (about $545M in 2024, secondary
  estimate) and event passes. No credible payer-rate or ARPPU was
  found. Sources:
  <https://www.pocketgamer.biz/pokemon-go-celebrates-10th-anniversary-with-over-9bn-in-revenue/>,
  <https://www.pocketgamer.biz/pokmon-go-has-20m-weekly-active-players-nearly-nine-years-after-its-global-launch>.
  Lesson: paid **event tickets** (a clearly bounded, once-a-year or
  monthly experience) sell well without being power if the content is
  shared by everybody.
- **GeoGuessr** is the closest "web, real-world map, play in a browser"
  model. It ended free web play on 2024-02-01 and went subscription; the
  2026 price change put Pro Unlimited at $3.99/month billed yearly
  ($47.88/year) and $6.99 monthly. Revenue estimates of about $30M ARR
  are from a newsletter and Dealroom **[unverified]**. Sources:
  <https://geoguessr.freshdesk.com/support/solutions/articles/206000067275-price-changes-2026>,
  <https://sportskeeda.com/esports/news-corpo-gonna-corpo-geoguessr-going-paid-ending-free-subscription-fans-disappointed>.
  Lesson: a map game can charge subscription; but removing free play
  angered fans. Terrastead should keep a full free game.
- **Minecraft Realms Plus** (about $7.99/month at launch in 2019) sells
  convenience (hosted shared world) plus bundled cosmetics that lapse
  with the subscription. Source:
  <https://www.malaymail.com/news/tech-gadgets/2019/12/06/what-the-minecraft-switch-to-realms-plus-means-for-console-computer-and-mob/1816641>
  [dated]. Lesson: hosting a group's own space is a sellable service
  (see "city hosting" below).
- **Habbo Club** (about $5/month in 2007, perks mostly cosmetic) and
  Second Life premium (old per-user ARPU figures: about $9.30/month vs
  $1.30 for Habbo) are the long-running precedents for a cosmetic and
  space-based economy **[unverified, 2007 to 2019 data]**. Sources:
  <https://jgonzalezferrer.substack.com/p/what-made-habbo-successful-virtual>,
  <https://kotaku.com/how-casual-mmogs-are-making-money-5016482>.
- **Roblox:** Premium subscription payouts to creators were deprecated
  on 2025-07-24 and replaced by "Creator Rewards" (60-day hold, driven by
  engagement of Active Spenders). Source:
  <https://create.roblox.com/docs/production/monetization/engagement-based-payouts>.
  Lesson: platforms that share revenue with creators attract content, but
  Terrastead has no UGC by design, so this only matters for a possible
  later creator programme.
- **Discord, Telegram, Reddit** also offer in-platform payments with fees
  (Telegram Stars about 30% per a third-party blog **[unverified]**;
  Discord figures unconfirmed). See section 3.

### Ideas ranked for Terrastead (none sells power)

1. **Annual and family/household plan** for Citizen+ (Duolingo lesson).
   Cheap to build in Stripe; likely lifts ARPU and retention.
2. **Seasonal "Season ticket" (cosmetic pass).** Free track plus paid
   track of cosmetics tied to real seasons and holidays by country.
   Battle-pass conversion data is not public in a reliable form
   **[unverified]**; keep it opt-in, no FOMO timers on anything with
   gameplay value, and sell past seasons later so it stays fair.
3. **Gifting** Citizen+ months and cosmetics to a friend (Habbo and
   Roblox-style social gifting). Natural viral loop; needs fraud limits.
4. **Supporter pack / founder badge** (one-off, e.g. €20 to €40): name in
   the in-world "credits" building, founder plot-marker colour. Pure
   status. Do this early, while the game is small and goodwill is high.
5. **Printable and physical keepsakes:** a poster or PDF of "your city in
   Terrastead" (stylised map of your plots, your neighbourhood, with real
   OSM attribution). Print-on-demand partners keep inventory at zero.
   Margin per item is small; the value is sharing and word of mouth.
   Check ODbL attribution on printed maps (OpenStreetMap contributors).
6. **City hosting / "city hall" tools for groups:** private council
   rooms, custom ballots for a club, a school class or a village
   (Realms Plus analogue). Fits the later education licence.
7. **Event tickets** for city events or festivals (Pokémon GO lesson),
   cosmetic rewards only.
8. **Not recommended:** loot boxes, random cosmetic packs (regulatory
   exposure in the EU), "speed-ups", any purchasable advantage in votes
   or council weight, selling extra plots or slots.

### Recommendation for Terrastead (ranked by value/effort)

- **Do now:** Citizen+ with monthly and annual plan, plus a one-off
  Supporter pack. Lowest effort (Stripe Checkout and Billing), proven.
- **Do next:** gifting and a family plan; a small cosmetic season.
- **Do later:** printable city poster (via a print-on-demand API), group
  hosting, event tickets.
- Plan the model for 1 to 3% payers and a few euros ARPPU per month; the
  design target "small paying share carries the game" depends on keeping
  per-free-player cost near zero.

---

## 2. More B2B flows

### Norms from comparable location products

- **Pokémon GO sponsored locations:** in 2017 Niantic said sponsors pay
  under $0.50 per daily unique visit (cost-per-visit model); McDonald's
  Japan's scale was estimated by press at up to hundreds of thousands of
  dollars per day [estimate]. Niantic later opened self-serve
  sponsorship to small businesses at about $30/month per PokéStop
  [dated, price unverified]. Sources:
  <https://techcrunch.com/2017/05/31/pokemon-go-sponsorship-price>,
  <https://nianticlabs.com/blog/sponsored_loc>. The game is now owned by
  Scopely (sold for $3.5B, 2025):
  <https://techcrunch.com/2025/03/12/pokemon-go-maker-niantic-is-selling-its-games-division-to-scopely-for-3-5b>.
  Current sponsorship terms under Scopely: not found.
  Lesson: pay-per-verified-visit works, and visits are measurable
  in-game. It also drew criticism for steering kids to fast food, so
  keep categories clean.
- **Google Business Profile:** the basic profile is free
  (<https://google.ca/business>). Claiming and correcting a listing is a
  utility, not a product to rent. This is the benchmark for Verified: it
  must stay free.
- **Yelp:** paid ads, with no term contract for self-serve and a page
  "Upgrade Package"; ending ads is separate from deleting the listing
  (<https://www.signpost.com/blog/how-to-cancel-yelp-ads-what-you-need-to-know-as-a-business-owner-in-2022/>).
  Reputation: widely criticised sales tactics.
- **Foursquare, TripAdvisor:** claim flows and paid tiers exist, but I did
  not find their current terms **[unverified]**.

### B2B ideas ranked

| Flow | Buyer | Fit | Player-trust risk |
|---|---|---|---|
| Landmarks Plus/Pro (existing) | local business | strong | low if no overlay ads |
| Redeemable offers, pay-per-redemption add-on | local business | strong, measurable | low if code-based, no tracking |
| Sponsored city events (existing plan) | tourism boards, DMOs, municipalities | strong | low if labelled |
| "Local jobs" board (real vacancies appear as in-world job offers) | employers, councils | medium, nice with job mechanic | medium: must not misrepresent pay; needs moderation |
| Education licences | schools, municipalities | good, civics sandbox | low; needs child privacy (GDPR Art. 8, age rules) |
| Brand cosmetics (e.g. a sports club kit) | clubs, brands | medium | medium: avoid alcohol, gambling, fast food to minors |
| Real-estate agencies: "featured listing" overlay | agents | high demand but off-brand | high: looks like pay-to-win and distorts the game economy; **avoid** |
| Aggregated insights (footfall by street, popular categories) | cities, retail associations | possible | high: needs strict k-anonymity (e.g. no cell under 20 players), no individual data; do last or never |

- **Tourism boards / DMOs:** sponsor a "Discover [region]" trail or
  seasonal event with clearly labelled sponsorship; sell by flat fee, not
  per visitor, to avoid pushing players around. **[Pricing unverified;
  needs customer interviews.]**
- **Smart-city / civic education:** councils like "participatory
  budgeting" games. Offer a licensed civics mode with the city's real
  open data. Long sales cycle (6 to 18 months, typical for public
  procurement), small ticket first (pilot).
- **Ethics and trust rules:** label everything sponsored; no personal
  data leaves the game; offers are structured, not free text; no
  targeting of minors; businesses never see individual players; no pay
  to remove a competitor or to buy a "top" position in general player
  lists (only a clearly separate "Local favourites" shelf).

### Recommendation for Terrastead (ranked by value/effort)

1. Ship Landmarks as specced; add **pay-per-redemption** option (small
   fee per redeemed code, e.g. €0.20 to €0.50, capped monthly) as an
   alternative to Pro. Mirrors the cost-per-visit norm and is
   measurable. Needs price testing.
2. **Sponsored city events** from tourism boards: sell 3 to 5 pilots
   locally before building any self-serve tool.
3. **Education pilot** with 2 to 3 schools; free pilot, then licence.
4. Local jobs board: later, once the job mechanic has volume.
5. Insights product: park it. Only publish aggregate stats shown to the
   business about its own place.
6. Reject real-estate "featured" overlays and individual-level data
   sales outright.

---

## 3. Facebook and other viral surfaces

### Facebook Instant Games: status in 2026

- Still active but being consolidated. Web Games on Facebook were
  announced to sunset on 2026-09-30; Instant Games created before
  2025-08-01 must move to the **Zero Permissions** connection by
  2026-09-30; new games must use it. Meta's changelog (updated
  2026-08-03) also says banner ads are being deprecated. Sources:
  <https://developers.facebook.com/blog/post/2025/07/31/web-and-instant-games-changes/>,
  <https://developers.facebook.com/documentation/games/whats-new/changelog/>.
  Today is after those dates; I could not confirm what happened after
  them **[unverified]**.
- **Fit for a WebGL game with CDN tiles:**
  - Games can call your own backend with `fetch`, XHR or WebSockets over
    HTTPS with CORS; initial bundle is recommended under 5 MB (3 MB
    ideal), with lazy loading of the rest. Upload cap quoted as 200 MB
    in one page and 400 MB zip in another **[conflicting]**. Source:
    <https://developers.facebook.com/documentation/games/build/faq>.
    Streaming map tiles from our CDN is technically allowed; the main
    problem is the initial load size and mobile webview performance.
  - **Revenue share: 30% on in-app purchases, payments must use Meta's
    SDK**; external URLs cannot be opened from the game (use
    `shareAsync`/`updateAsync`). That blocks our Stripe-on-web model and
    the Landmarks "go to business site" links inside the frame.
  - Zero Permissions limits data shared outside Meta, so you cannot rely
    on a Facebook identity or friend graph to link to Terrastead
    accounts. Social features are limited to Meta's contexts
    (share/challenge via the SDK).
  - Needs a separate build of the game as a constrained Instant Games
    bundle, plus quality-guideline review.
- **Expected value:** low. High engineering cost for a cut-down build in
  a platform that Meta is shrinking; contradicts web-first payments and
  the rich map experience. Skip unless a casual mini-game spin-off
  makes sense later (e.g. "guess the city" built on our data).

### Facebook cheap wins (no Instant Games)

- **Share links with Open Graph tags** (title, image, description) on
  Terrastead pages, so a pasted link shows a map card of the city/plot.
  Costs only server-side rendered meta tags and an image generator
  endpoint. Works on Facebook, WhatsApp, Telegram, Discord, Slack, X.
- **Facebook Login** is useful as sign-in (section 4) but friend lists
  need review and are mostly gone; do not count on friend invites.
- **Policy:** Meta bans rewarding people for posting or liking and, in
  older developer policy, rewarding invites with points; it allows
  rewarding the invitee, for example an item discount for friends who
  join. Sources:
  <https://developers.facebook.com/docs/apps/policies/policies-deep-dive/>,
  <https://transparency.meta.com/policies/community-standards/spam/>
  [older pages; check current Platform Terms]. Design: reward the
  **new player** (e.g. cosmetic welcome set) and a cosmetic for the
  inviter only when the friend reaches an in-game milestone, not for the
  share itself.
- **Groups and Pages:** a Facebook Page and per-city Groups (run by
  volunteers) cost only moderation time and suit local identity
  ("Play Berlin"). Gaming video: low value without a streamer
  programme (Facebook Gaming Creator Program is ending:
  <https://respawn.outlookindia.com/amp/story/gaming/gaming-news/facebook-gaming-creator-program-is-ending-in-2025>).

### Other viral surfaces

| Surface | What it takes | Cost / rules | Value |
|---|---|---|---|
| WhatsApp / Messenger share links | OG-tagged deep links, "invite to my city" URL with a referral code | Free; no incentive for the share itself | High |
| Discord Activity (Embedded App SDK) | iframe version in a Discord voice channel; Discord handles SKUs/IAP via `startPurchase()` | SDK free; platform fee unconfirmed **[unverified]**; iframe must proxy through Discord's URL mapping, CSP constraints | Medium; needs a trimmed "visit my city together" mode. Source: <https://docs.discord.com/developers/monetization/implementing-iap-for-activities> |
| Telegram Mini App | Our web app opened inside Telegram; share via bot links | Digital purchases via Telegram Stars (about 30% **[unverified]**); more than 500M monthly Mini App users per Telegram. Source: <https://telegram.org/blog/Telegram-Stars> | Medium; audience skews to crypto/clicker games, watch quality |
| Reddit (Devvit Web) | Rebuild as a small daily-game post (Three.js/Phaser allowed) | Developer Funds paid on engagement; programme "extended until July 31, 2026, then a new model" **[unverified]** (<https://developers.reddit.com/>) | Low-medium; good for a "daily city guess" game |
| TikTok | Short videos of the world; no SDK needed | Content effort, not code | Medium; screen-recordable replay of a city's year is cheap to make |
| Referral programme (own) | Invite code, rewards on friend milestone | Free; follow policies above | High |

### Recommendation for Terrastead (ranked by value/effort)

1. **OG share cards and deep links** for city, plot, council vote and
   weekly result ("My city grew 12%"). Few days of work, works on every
   network.
2. **Own referral programme** (invitee welcome cosmetic; inviter reward
   at friend milestone), plus gifting from section 1.
3. **Facebook Login** (as part of section 4) for sign-up convenience.
4. **Local-first community:** city-level Facebook Groups and Discord
   server run by volunteers.
5. **Discord Activity** as a later co-op "visit together" experiment.
6. **Telegram Mini App / Reddit post:** later, cheap tests only.
7. **Skip Instant Games** for now.

---

## 4. Social login how-to (own Rust backend)

General design: server-side **Authorization Code flow with PKCE**,
state and nonce, the backend exchanges the code and verifies the ID
token (signature via the provider's JWKS, `iss`, `aud`, `exp`, `nonce`).
In Rust: the `openidconnect` or `oauth2` crates plus `jsonwebtoken`.
Store `(provider, sub)` as the stable key; email is only a hint (Apple
and Facebook emails can be missing, private, or unverified). Allow
account linking only after the user is logged in, or after verifying
the email. Also build: a **privacy policy URL**, a **data deletion
endpoint/instructions**, and a "delete my account" flow (GDPR).

### Google

1. Create a Google Cloud project; configure the OAuth consent screen
   (app name, support email, authorised domain `terrastead.world`,
   privacy policy and terms links).
2. Create OAuth client, type "Web application"; add redirect URI such
   as `https://terrastead.world/auth/google/callback` and JS origins.
3. Request scopes `openid email profile` only. Google says apps that
   request only these basic scopes may not need verification; to show
   your app name and logo you must submit for brand verification
   (typical first email in 3 to 5 days; most requests answered in
   24 to 72 hours is a figure from Apps Script docs). Sources:
   <https://support.google.com/cloud/answer/10311615>,
   <https://support.google.com/cloud/answer/13461325>.
4. Publish the app (move out of "Testing" so non-test users can sign
   in). Alternative: Google Identity Services "One Tap" button; the
   server still verifies the ID token.
- Cost: free.

### Facebook / Meta

1. Create a developer account and an app at developers.facebook.com
   using the "Authenticate and request data from users with Facebook
   Login" use case. Add the app's privacy policy URL, app icon, category
   and business email.
2. Add Valid OAuth Redirect URI(s) (exact HTTPS match).
3. Permissions: `public_profile` and `email` need no App Review and are
   granted automatically to Facebook Login apps, but the app must be in
   **Live mode** for users outside your app roles. Any more permission
   triggers review. Sources:
   <https://developers.facebook.com/documentation/facebook-login/web>,
   <https://developers.facebook.com/documentation/development/graph-api/overview/access-levels>.
4. Provide a **Data Deletion Request** callback (HTTPS, receives a
   signed request, returns JSON with `url` and `confirmation_code`) or
   a deletion instructions URL. Source:
   <https://developers.facebook.com/documentation/development/create-an-app/app-dashboard/data-deletion-callback>.
5. Business verification is required for advanced permissions and
   some App Review flows, not for plain login with the two basic
   permissions (Meta wording is not fully explicit: **verify in the
   dashboard**). Source:
   <https://developers.facebook.com/documentation/development/trust-center>.
- Cost: free. Time: app Live mode is immediate if the checklist is
  complete; business verification, if asked, can take days to weeks
  **[unverified]**.
- Caveat: Facebook email may be absent; use `sub` (app-scoped ID).

### Apple

1. Enrol in the Apple Developer Program: **$99/year** (prices vary by
   region; waiver for nonprofits/education/government). Individuals
   need no D-U-N-S; organisations need a D-U-N-S number (up to 5 business
   days plus 2 for Apple to receive it) and a binding-authority check.
   Apple's review time is unpublished and forum reports in 2026 describe
   multi-week delays. Sources:
   <https://developer.apple.com/help/account/membership/program-enrollment/>,
   <https://developer.apple.com/support/D-U-N-S/>,
   <https://developer.apple.com/forums/thread/822540>.
2. In Certificates, Identifiers & Profiles: create an **App ID** with
   Sign in with Apple enabled (a primary App ID is required even for
   web-only use), then a **Services ID** (this is the OAuth
   `client_id`), enable Sign in with Apple, and register the domain
   `terrastead.world` and the **return URL** (absolute HTTPS URL).
   Domain verification: serve Apple's file at
   `/.well-known/apple-developer-domain-association.txt`. Sources:
   <https://developer.apple.com/help/account/capabilities/configure-sign-in-with-apple-for-the-web>,
   <https://developer.apple.com/documentation/signinwithapple/configuring-your-environment-for-sign-in-with-apple.md>.
3. Create a **Sign in with Apple key** (private `.p8`, downloadable
   once; store it as a secret). Your server signs a short-lived ES256
   JWT as the `client_secret` (max 6 months validity; Team ID, Key ID,
   Services ID).
4. Scopes `name email`. Apple returns name and email **only on the
   first authorisation**, and the user may hide the email behind a
   private relay address. To email relay users, register your sending
   domain and SPF/DKIM-signed sender in "Sign in with Apple for Email
   Communication", or mail bounces. Apple POSTs the callback
   (`response_mode=form_post`), so allow cross-site POST and cookie
   `SameSite=None` or use state storage on the server.
5. Apple requires Sign in with Apple only for App Store apps that offer
   other social logins; this is not required for a pure web app, but it
   is a good offer for iPhone users.
- Cost: $99/year. Time: days to weeks.

### Practical order and data

- Do **Google first** (free, fast), then **Facebook**, then **Apple**
  when the $99 enrolment is justified or a native wrapper is planned.
- Keep a plain email magic-link login too, so no account is hostage to
  a third party.
- Publish a privacy policy that lists what each provider returns, the
  data deletion route (`/account/delete` and the Meta callback), and
  retention. Request the minimum scopes.

### Recommendation for Terrastead (ranked by value/effort)

1. Google sign-in (basic scopes, brand verification submitted).
2. Magic-link email as a no-vendor fallback.
3. Facebook sign-in (Live mode, deletion callback, privacy URL).
4. Apple (when budget and demand justify; start enrolment early
   because of review delays).

---

## 5. Landmarks retention: what happens on cancel

### Comparables

- **Google Business Profile:** the core profile is free, so there is no
  cancel-and-lose-listing mechanism for it; paid products are ads
  (<https://google.ca/business>).
- **Yelp:** cancelling ads (no term contract for self-serve) is
  separate from the listing, which stays; deleting the whole account
  removes the listing and reviews. Whether paid page upgrades
  disappear on cancel was not documented in what I read
  **[unverified]** (<https://www.signpost.com/blog/how-to-cancel-yelp-ads-what-you-need-to-know-as-a-business-owner-in-2022/>).
  Yelp's reputation shows what aggressive retention costs.
- **TripAdvisor, Foursquare, Niantic sponsored locations:** current
  cancel behaviour not found **[unverified]**. Niantic's model is
  cost-per-visit sponsorship, which simply stops when the contract ends.
- Pattern: the **listing itself is a public fact** and stays; paid
  **promotion and extras** stop.

### Risks of a "hostage" downgrade

- **Legal:** under the EU (and UK) consumer and unfair-commercial-practice
  rules, using a business's real name and trademark in a place that
  is then renamed or degraded after cancellation could look like coercion;
  reverting to a machine-generated name when OSM already has the real
  name makes little sense (the OSM name is the base). Also GDPR rights
  for sole traders. **I am not a lawyer; get a short review of the
  terms** before launch. Trademark disputes are a separate risk (see
  logos below).
- **Reputational:** "pay or we erase your business from the map" is
  extortion framing, and Google's own free profile makes it a bad
  comparison.
- **Game trust:** players who rely on a landmark's name would see it
  flicker.

### Recommendation for Terrastead (ranked by value/effort)

1. **Keep the promise already written in `business-landmarks.md`:**
   on cancel, the place stays Verified, protected and correctly named.
   Only paid extras switch off: custom logo sign, offers, decorations,
   featured shelf, extra stats, extra locations.
2. **Downgrade, never delete:** on cancel, replace the logo sign with the
   standard template sign showing the real name (text only), keep
   hours and category, retain the badge, and keep the data for 90 days
   so a re-subscribe restores everything instantly.
3. **Active offers:** end them on the billing period end with a clear
   email, and let already-issued codes remain valid until their expiry
   (avoid a stranded customer at a counter).
4. **Verified remains free** and is the funnel: free Verified is the
   Google-Business-Profile equivalent and builds the claim base.
5. **Lapsed verification only on proof of ownership change** (or no
   response to a periodic re-check), not on non-payment.
6. **Takeover protection** (no player can buy the place) stays for
   Verified; this is the real value the business already gets for free.
7. Add a "Founding Landmark" lifetime badge as a loyalty hook rather
   than a hostage mechanic.

---

## Top actions overall (value/effort)

1. OG share cards, referral codes, gifting (low effort, viral).
2. Google sign-in, then Facebook; Apple later.
3. Citizen+ annual/family plan and Supporter pack.
4. Landmarks as specced, with free Verified retained after cancel; test
   pay-per-redemption.
5. Pilots: 3 tourism or city events, 2 or 3 schools.
6. Park: Instant Games, insights data product, real-estate overlays.

## Open questions

- Current Discord and Telegram revenue shares (verify in official terms).
- TripAdvisor, Foursquare and Yelp downgrade behaviour (read their
  business terms).
- Meta Instant Games state after the 2026-09-30 deadline.
- Real conversion and ARPPU: measure in a closed beta before pricing.
- Legal review of Landmarks terms, ODbL attribution on printed maps, and
  minors' data in education licences.
