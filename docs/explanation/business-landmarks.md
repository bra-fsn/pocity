# Terrastead for Business — Landmarks

*Draft copy for the page at `terrastead.world/business`. The page text is
first, then internal notes.*

---

## Your place, alive on the map of your city

Terrastead is a city-building game played on the **real world**. Every
street and every building is real, and so is your shop. People explore
their own neighbourhood in the game, and their avatars walk the real
streets, eat at the real cafés and shop at the real stores.

**Your business is probably already in the game.** Claim it, and make it
a **Landmark**.

## What is a Landmark?

A Landmark is a real place verified by its real owner. It shows:

- your **real name and logo**, on a sign built in the game's style;
- your **opening hours**, category and website;
- a **Landmark badge**, so players know the place is real and verified;
- optionally, a **real-world offer** for players who visit in the game.

Landmarks are protected. No player can buy, rename or take over your
place in the game. It stays exactly how you set it up.

## Why it's good for you

- **Locals see you.** Players start in their own city and spend their time
  around their own streets. These are your neighbours and potential
  customers, not anonymous traffic from the other side of the world.
- **You are part of their day.** Avatars follow daily routines: breakfast
  at a café, a gym after work, groceries on the way home. When a player's
  avatar visits you every morning, your name sticks.
- **Turn game visits into real visits.** Offer a small perk, such as "10%
  off your first coffee". Players who visited you in the game get a code
  they can redeem at your counter.
- **Clear, honest numbers.** See how many players saw your sign, how many
  avatars visited, and how many codes were redeemed, each week. Everything
  is aggregated and anonymous.
- **Your listing stays correct.** You control your name, hours and
  category, instead of whatever is in the map data.
- **Be first in your street.** Early Landmarks get a **Founding Landmark**
  badge that is kept forever.

## What you get

| | **Verified** — free | **Plus** — €9 / month | **Pro** — €29 / month |
|---|---|---|---|
| Landmark badge, protected from takeover | ✓ | ✓ | ✓ |
| Correct name, hours, category, website | ✓ | ✓ | ✓ |
| Logo sign in the game's style (from template) | — | ✓ | ✓ |
| Real-world offer with redeemable codes | — | 1 active | up to 5 active |
| Weekly stats (views, avatar visits, redemptions) | basic | full | full + export |
| Seasonal decorations for your place | — | ✓ | ✓ |
| Featured in your city's "Local favourites" | — | — | ✓ |
| Local events ("Happy hour", "Tasting week") shown on the map | — | — | ✓ |
| Several locations under one account | — | — | ✓ |

*Prices are introductory and per location, excluding VAT.*

## How it works

1. **Find your place** on the map at terrastead.world/business.
2. **Verify** that you own or manage it, using one of these: an email at
   your website's domain, a phone call to the listed number, a postcard
   with a code, or a business-registry document.
3. **Set it up.** Choose your sign template, colours and logo, then enter
   your hours and offer. Each change is checked before it goes live,
   usually within a day.
4. **You're live.** Players see your Landmark, avatars start visiting, and
   your weekly stats arrive by email.

## Our promises

- **No pay-to-win and no ads overlaid on the game.** Landmarks look like
  part of the world, not banners.
- **Player privacy.** You never receive personal data about players, only
  aggregated counts. Players redeem a code at your counter. Nothing is
  tracked outside the game.
- **Your brand stays safe.** No one can change your sign, rename your place
  or leave content on it. The game has no free-text graffiti or uploads by
  design.
- **Cancel anytime.** If you leave, your place stays verified and correct
  for free. Only the paid extras switch off. Your stats are kept for 90
  days in case you come back, and offer codes you already gave out stay
  valid until they expire.

## FAQ

**My place isn't on the map.**
The map comes from OpenStreetMap. Add your business there, or tell us and
we'll add it. It usually appears in the game within days.

**A player already runs a business in my building in the game.**
When you claim it, the game buys the player out at full market value plus
a bonus, and the place becomes your Landmark. The player is notified and
keeps the coins.

**Can I advertise other things, prices or political messages?**
No. Signs and offers follow simple rules: your real business, real offers,
and nothing misleading or offensive. This keeps the game pleasant for
everyone, including your customers.

**Can players leave reviews of my business?**
Not about your real business. Players react to places in the game with
preset emojis only, so there are no written reviews to moderate or fight.

**Do I need to play the game?**
No. You manage everything from the business dashboard.

---

## Internal notes

- **Rules for Landmarks in the game:**
  - The place is NPC-run, so it serves customers as part of NPC supply
    and cannot be bought.
  - Its plot row is flagged `landmark`, and OSM updates to the geometry
    still apply.
- **Signs:**
  - Built from a template: shape × palette × the logo placed into a fixed
    frame.
  - Logos are human-reviewed. They may not contain text other than the
    brand name, and no people.
- **Offers:**
  - Structured fields only: the discount type, the amount, an item
    category and an expiry date.
  - The offer text is generated from those fields in every supported
    language.
  - Free text is not allowed.
- **Codes:**
  - one-time, short and tied to the avatar's visit;
  - the merchant enters the code in their dashboard to mark it redeemed;
  - no player identity is shared.
- **Verification** costs us almost nothing for email or domain and phone
  checks. Postcards cost about €1 each, so use them only as a fallback.
- **Metrics to validate before fixing prices:** the free-to-paid
  conversion rate, and redemptions per Landmark per month.
- **Legal:**
  - business terms covering the content rules and takedown;
  - VAT handling via the payment provider, for EU one-stop-shop
    reporting;
  - trademarks: the owner states they have the right to use the brand.
- **Chains** (many locations) are the Pro tier at first. A separate brand
  deal is possible later, but keep the visual rules identical, so a chain
  never dominates a street visually.
