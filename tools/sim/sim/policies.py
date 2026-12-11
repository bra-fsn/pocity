"""Archetype policies. Each bot plays through the HTTP API."""

from __future__ import annotations

import random
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from typing import Any
from zoneinfo import ZoneInfo

from sim import log
from sim.api import ApiError, Session, TerraClient
from sim.mail import wait_for_token
from sim.pacing import bot_seed, choice_budget, choice_days_for
from sim.records import EventLog
from sim.scenario import ARCHETYPES, Scenario
from sim.timeutil import iso_z
from sim.vocab import CATEGORIES, PRICE_LEVELS

# Local hour, action. Choices are filtered by the rate-limit budget.
SLOTS: dict[str, list[tuple[int, str]]] = {
    "drifter": [(7, "choice_morning"), (17, "choice_evening")],
    "renter": [(7, "choice_morning"), (12, "consider_upgrade"), (17, "choice_evening")],
    "landlord": [(7, "choice_morning"), (18, "consider_buy"), (17, "choice_evening")],
    "shopkeeper": [
        (7, "choice_morning"),
        (11, "consider_shop"),
        (17, "choice_evening"),
        (18, "weekly"),
    ],
    "flipper": [
        (7, "choice_morning"),
        (11, "scan_auctions"),
        (16, "scan_auctions"),
        (17, "choice_evening"),
    ],
    "politician": [(7, "choice_morning"), (17, "choice_evening"), (19, "civic")],
    "absent": [(7, "choice_morning"), (10, "consider_buy"), (17, "choice_evening")],
}

RENTERS = {"renter", "shopkeeper", "politician"}


@dataclass
class Bot:
    index: int
    bot_id: str
    archetype: str
    profession: str
    hobbies: list[str]
    email: str
    name_parts: dict[str, str]
    choice_days: set[int]
    rng: random.Random
    session: Session
    cookie: str | None = None
    account_id: str | None = None
    onboarded: bool = False
    housing: str = "homeless"
    balance: int = 0
    escrow: int = 0
    deposit: int = 0
    equity: int = 0
    mortgage_debt: int = 0
    profit: int = 0
    rent_per_day: int = 0
    home_plot_id: str | None = None
    holdings: list[dict[str, Any]] = field(default_factory=list)
    businesses: list[dict[str, Any]] = field(default_factory=list)
    price_level: str = "standard"
    staff: int = 1
    hill_sign: int = 1
    hill_lever: str = "price"
    last_week: int | None = None
    before_patch: dict[str, Any] | None = None
    opened: bool = False
    bid_plots: set[str] = field(default_factory=set)
    listed: set[str] = field(default_factory=set)
    ran: bool = False
    voted: bool = False
    proposed: bool = False
    seen: set[str] = field(default_factory=set)
    failed: bool = False


@dataclass
class Ctx:
    client: TerraClient
    scenario: Scenario
    events: EventLog
    start_date: Any
    tz: ZoneInfo
    opened: dict[str, int]
    choices_used: int = 0


def build_bots(scenario: Scenario, names: dict[str, list[str]]) -> list[Bot]:
    counts = scenario.counts()
    budget = choice_budget(
        scenario.bots,
        scenario.days,
        scenario.tick_acceleration,
        scenario.rates.mutate_per_s,
        scenario.rates.mutate_burst,
    )
    per_bot = budget // scenario.bots if scenario.bots else 0
    day_slots = per_bot // 2
    bots: list[Bot] = []
    index = 0
    adjectives = names["adj"] or ["quiet"]
    nouns = names["noun"] or ["river"]
    for archetype in ARCHETYPES:
        spec = scenario.archetypes[archetype]
        for _ in range(counts.get(archetype, 0)):
            rng = random.Random(bot_seed(scenario.seed, index))
            bots.append(
                Bot(
                    index=index,
                    bot_id=f"bot-{index:04d}",
                    archetype=archetype,
                    profession=spec.professions[index % len(spec.professions)],
                    hobbies=list(spec.hobbies[:2] or ["reading"]),
                    email=f"bot-{index:04d}-{scenario.seed}@sim.terrastead.local",
                    name_parts={
                        "adj": adjectives[index % len(adjectives)],
                        "noun": nouns[(index * 3) % len(nouns)],
                    },
                    choice_days=choice_days_for(index, scenario.seed, scenario.days, day_slots),
                    rng=rng,
                    session=Session(namespace=f"bot-{index:04d}"),
                )
            )
            index += 1
    return bots


def plan_events(
    bots: list[Bot], start_local: datetime, days: int, tz: ZoneInfo
) -> list[tuple[datetime, int, int, str, str]]:
    from datetime import UTC

    events: list[tuple[datetime, int, int, str, str]] = []
    seq = 0
    origin = start_local.astimezone(tz)
    for bot in bots:
        events.append(
            (origin.astimezone(UTC) + timedelta(seconds=bot.index), 1, seq, "signup", bot.bot_id)
        )
        seq += 1
        for day in range(days):
            if bot.archetype == "absent" and day >= 3:
                continue
            local_date = origin.date() + timedelta(days=day)
            for hour, action in SLOTS[bot.archetype]:
                if action.startswith("choice") and day not in bot.choice_days:
                    continue
                if action == "weekly" and (day == 0 or day % 7 != 0):
                    continue
                jitter = bot.rng.randint(-15, 15)
                local = datetime(
                    local_date.year, local_date.month, local_date.day, hour, 0, tzinfo=tz
                )
                stamped = (local + timedelta(minutes=jitter)).astimezone(UTC)
                events.append((stamped, 1, seq, action, bot.bot_id))
                seq += 1
    end_day = origin.date() + timedelta(days=days)
    end_local = datetime(end_day.year, end_day.month, end_day.day, tzinfo=tz)
    cursor = origin
    while cursor < end_local:
        events.append((cursor.astimezone(UTC), 0, seq, "snapshot", ""))
        seq += 1
        cursor += timedelta(hours=1)
    events.sort()
    return events


def _utc():
    from datetime import UTC

    return UTC


async def perform(bot: Bot, action: str, ctx: Ctx, when: datetime) -> None:
    if bot.failed and action != "signup":
        return
    day = (when.astimezone(ctx.tz).date() - ctx.start_date).days
    if bot.archetype == "absent" and action != "signup" and day >= 3:
        return
    if bot.archetype == "drifter" and action in {
        "consider_buy",
        "consider_shop",
        "scan_auctions",
        "weekly",
    }:
        return
    try:
        if action == "signup":
            await _signup(bot, ctx, when)
        elif action in {"choice_morning", "choice_evening"}:
            slot = "morning" if action.endswith("morning") else "evening"
            await _choice(bot, ctx, when, slot)
        elif action == "consider_upgrade":
            await _upgrade(bot, ctx, when)
        elif action == "consider_buy":
            await _buy_home(bot, ctx, when)
        elif action == "consider_shop":
            await _shop(bot, ctx, when)
        elif action == "weekly":
            await _weekly(bot, ctx, when)
        elif action == "scan_auctions":
            await _auctions(bot, ctx, when)
        elif action == "civic":
            await _civic(bot, ctx, when)
        else:
            log.warning("unknown action", action=action, bot=bot.bot_id)
    except ApiError as exc:
        _emit(ctx, bot, when, action, False, code=exc.code, status=exc.status)
        if action == "signup":
            bot.failed = True
    await _notices(bot, ctx, when)


def _emit(ctx: Ctx, bot: Bot, when: datetime, action: str, ok: bool, **detail: Any) -> None:
    ctx.events.write(
        {
            "ts": iso_z(datetime.now(_utc())),
            "game_time": iso_z(when),
            "bot_id": bot.bot_id,
            "archetype": bot.archetype,
            "action": action,
            "ok": ok,
            "detail": detail,
        }
    )


def apply_me(bot: Bot, me: Any) -> None:
    if not isinstance(me, dict):
        return
    account = me.get("account") or {}
    if account.get("account_id"):
        bot.account_id = str(account["account_id"])
    wallet = me.get("wallet") or {}
    bot.balance = int(wallet.get("balance") or 0)
    bot.escrow = int(wallet.get("escrow") or 0)
    bot.deposit = int(wallet.get("deposit") or 0)
    avatar = me.get("avatar") or {}
    if avatar.get("housing"):
        bot.housing = str(avatar["housing"])
    bot.home_plot_id = avatar.get("home_plot_id")
    bot.holdings = [item for item in (me.get("holdings") or []) if isinstance(item, dict)]
    bot.equity = sum(
        int(item.get("value") or 0) for item in bot.holdings if item.get("status") == "owned"
    )
    if "mortgage_debt" in me:
        bot.mortgage_debt = int(me.get("mortgage_debt") or 0)
    businesses = [item for item in (me.get("businesses") or []) if isinstance(item, dict)]
    if businesses:
        bot.businesses = businesses
    if any("profit_centi" in item for item in businesses):
        bot.profit = sum(int(item.get("profit_centi") or 0) for item in businesses)
    bot.onboarded = bool(me.get("onboarded"))


async def _signup(bot: Bot, ctx: Ctx, when: datetime) -> None:
    await ctx.client.mutate(
        "POST",
        "/auth/magic-link",
        None,
        {"email": bot.email, "locale": ctx.scenario.locale},
        bot.session.next_key(),
    )
    token = await wait_for_token(ctx.client, bot.email)
    bot.cookie = await ctx.client.callback(token)
    if bot.archetype == "drifter":
        home: dict[str, Any] = {"type": "homeless"}
    elif bot.archetype in RENTERS:
        rental = await _cheapest_rental(bot, ctx, ceiling=3_000)
        if rental is None:
            home = {"type": "homeless"}
        else:
            home = {
                "type": "rent",
                "plot_id": rental["plot_id"],
                "rental_id": rental.get("rental_id"),
            }
            bot.rent_per_day = int(rental.get("rent_per_day") or 0)
    else:
        home = {"type": "homeless"}
    me, _cookie = await ctx.client.mutate(
        "POST",
        "/onboarding",
        bot.cookie,
        {
            "name_parts": bot.name_parts,
            "profession": bot.profession,
            "hobbies": bot.hobbies,
            "lon": ctx.scenario.center_lon,
            "lat": ctx.scenario.center_lat,
            "home": home,
        },
        bot.session.next_key(),
    )
    apply_me(bot, me)
    _emit(ctx, bot, when, "onboard", True, housing=bot.housing, home=home.get("type"))


async def _choice(bot: Bot, ctx: Ctx, when: datetime, slot: str) -> None:
    if not bot.onboarded or not bot.cookie:
        return
    payload = await ctx.client.get("/avatar/choices", bot.cookie)
    options: list[dict[str, Any]] = []
    if isinstance(payload, list):
        for block in payload:
            if isinstance(block, dict) and block.get("slot") == slot:
                options = [item for item in (block.get("options") or []) if isinstance(item, dict)]
    if not options:
        _emit(ctx, bot, when, "choice", False, slot=slot, reason="empty")
        return
    picked = options[bot.rng.randrange(len(options))]
    await ctx.client.mutate(
        "POST",
        f"/avatar/choices/{slot}",
        bot.cookie,
        {"option_id": picked.get("id")},
        bot.session.next_key(),
    )
    ctx.choices_used += 1
    _emit(ctx, bot, when, "choice", True, slot=slot, option=picked.get("id"))


async def _upgrade(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if bot.housing != "renter" or bot.rent_per_day <= 0 or not bot.cookie:
        return
    me = await ctx.client.get("/me", bot.cookie)
    apply_me(bot, me)
    if bot.balance <= 60 * bot.rent_per_day:
        return
    rental = await _cheapest_rental(bot, ctx, ceiling=None, above=bot.rent_per_day)
    if rental is None:
        return
    new_rent = int(rental["rent_per_day"])
    if bot.balance <= 60 * new_rent:
        return
    await ctx.client.mutate(
        "POST",
        "/rentals/rent",
        bot.cookie,
        {"plot_id": rental["plot_id"], "rental_id": rental.get("rental_id")},
        bot.session.next_key(),
    )
    bot.rent_per_day = new_rent
    bot.housing = "renter"
    _emit(ctx, bot, when, "rent", True, rent_per_day=new_rent, plot_id=rental["plot_id"])


async def _buy_home(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if not bot.cookie or bot.archetype == "drifter":
        return
    me = await ctx.client.get("/me", bot.cookie)
    apply_me(bot, me)
    rows = await _buyable(bot, ctx)
    residential = [row for row in rows if row.get("kind") == "residential"]
    if bot.archetype == "landlord":
        residential = [row for row in residential if _value(row) >= 400_000]
        residential.sort(key=lambda row: _value(row))
    else:
        residential.sort(key=lambda row: _value(row))
    owned = {str(item.get("plot_id")) for item in bot.holdings}
    for row in residential:
        if str(row.get("plot_id")) in owned:
            continue
        value = _value(row)
        down = value - int(value * 0.7)
        buffer = 10_000 if bot.archetype == "landlord" else 0
        if bot.balance < down + buffer:
            continue
        bought, _cookie = await ctx.client.mutate(
            "POST",
            "/market/buy",
            bot.cookie,
            {"plot_id": row["plot_id"], "max_price": value, "mortgage": True},
            bot.session.next_key(),
        )
        _emit(
            ctx,
            bot,
            when,
            "buy",
            True,
            plot_id=row["plot_id"],
            value=value,
            archetype=bot.archetype,
        )
        if bot.archetype == "landlord":
            quote = {}
            if isinstance(bought, dict):
                quote = bought.get("quote") or {}
            rent = int(
                quote.get("rent_per_day") or row.get("quote", {}).get("rent_per_day") or 4_500
            )
            listed, _cookie = await ctx.client.mutate(
                "POST",
                "/rentals/list",
                bot.cookie,
                {"plot_id": row["plot_id"], "rent_per_day": rent},
                bot.session.next_key(),
            )
            _emit(ctx, bot, when, "list_rental", True, plot_id=row["plot_id"], rent_per_day=rent)
            _ = listed
        apply_me(bot, await ctx.client.get("/me", bot.cookie))
        return


async def _shop(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if not bot.cookie:
        return
    if bot.opened and bot.businesses:
        biz_id = str(bot.businesses[0].get("business_id"))
        biz = await ctx.client.get(f"/business/{biz_id}", bot.cookie)
        if isinstance(biz, dict) and "profit_centi" in biz:
            bot.profit = int(biz.get("profit_centi") or 0)
        return
    if bot.housing == "homeless":
        rental = await _cheapest_rental(bot, ctx, ceiling=3_000)
        if rental is not None:
            await ctx.client.mutate(
                "POST",
                "/rentals/rent",
                bot.cookie,
                {"plot_id": rental["plot_id"], "rental_id": rental.get("rental_id")},
                bot.session.next_key(),
            )
            bot.housing = "renter"
            bot.rent_per_day = int(rental.get("rent_per_day") or 0)
    me = await ctx.client.get("/me", bot.cookie)
    apply_me(bot, me)
    if bot.housing == "homeless":
        _emit(ctx, bot, when, "open_business", False, reason="homeless")
        return
    category = _underserved(ctx, bot.rng)
    rows = [row for row in await _buyable(bot, ctx) if row.get("kind") == "commercial"]
    rows.sort(key=lambda row: _dist(row, ctx))
    for row in rows:
        value = _value(row)
        down = value - int(value * 0.7)
        if bot.balance < down:
            continue
        await ctx.client.mutate(
            "POST",
            "/market/buy",
            bot.cookie,
            {"plot_id": row["plot_id"], "max_price": value, "mortgage": True},
            bot.session.next_key(),
        )
        opened, _cookie = await ctx.client.mutate(
            "POST",
            "/business",
            bot.cookie,
            {"plot_id": row["plot_id"], "category": category, "name_parts": bot.name_parts},
            bot.session.next_key(),
        )
        if isinstance(opened, dict):
            bot.businesses = [opened]
            bot.opened = True
            ctx.opened[category] = ctx.opened.get(category, 0) + 1
            _emit(
                ctx,
                bot,
                when,
                "open_business",
                True,
                business_id=opened.get("business_id"),
                category=category,
                plot_id=row["plot_id"],
            )
        apply_me(bot, await ctx.client.get("/me", bot.cookie))
        bot.opened = True
        return


async def _weekly(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if not bot.cookie or not bot.businesses:
        return
    biz_id = str(bot.businesses[0].get("business_id") or "")
    if not biz_id:
        return
    biz = await ctx.client.get(f"/business/{biz_id}", bot.cookie)
    if not isinstance(biz, dict):
        return
    series = [row for row in (biz.get("series_30d") or []) if isinstance(row, dict)]
    week = sum(int(row.get("revenue") or 0) - int(row.get("costs") or 0) for row in series[-7:])
    if "profit_centi" in biz:
        bot.profit = int(biz.get("profit_centi") or 0)
    patch: dict[str, Any] = {}
    if bot.last_week is not None and week < bot.last_week and bot.before_patch:
        patch = dict(bot.before_patch)
        bot.hill_sign *= -1
    else:
        bot.before_patch = {"price_level": bot.price_level, "staff": bot.staff}
        patch = _hill_step(bot)
    bot.last_week = week
    if not patch:
        return
    updated, _cookie = await ctx.client.mutate(
        "PATCH",
        f"/business/{biz_id}",
        bot.cookie,
        patch,
        bot.session.next_key(),
    )
    if isinstance(updated, dict):
        if "price_level" in updated:
            bot.price_level = str(updated["price_level"])
        if "staff" in updated:
            bot.staff = int(updated["staff"])
        if "profit_centi" in updated:
            bot.profit = int(updated["profit_centi"])
    _emit(ctx, bot, when, "patch_business", True, patch=patch, week_profit=week)


async def _auctions(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if not bot.cookie or bot.archetype == "drifter":
        return
    me = await ctx.client.get("/me", bot.cookie)
    apply_me(bot, me)
    auctions = await ctx.client.get("/auctions", bot.cookie, bbox=_bbox(ctx))
    if not isinstance(auctions, list):
        auctions = []
    for auction in auctions:
        if not isinstance(auction, dict) or auction.get("status") == "settled":
            continue
        plot_id = str(auction.get("plot_id") or "")
        value = int(auction.get("value") or 0)
        if value <= 0:
            plot = await ctx.client.get(f"/world/plot/{plot_id}", bot.cookie)
            if isinstance(plot, dict):
                value = int(plot.get("value") or 0)
        if value <= 0:
            continue
        cap = int(value * 0.60)
        top = int(auction.get("top_bid") or 0)
        minimum = int(auction.get("min_bid") or 0)
        nxt = minimum if top <= 0 else max(minimum, int(top * 1.01) + 100)
        if nxt > cap or nxt > bot.balance:
            continue
        await ctx.client.mutate(
            "POST",
            f"/auctions/{auction.get('auction_id')}/bids",
            bot.cookie,
            {"amount": nxt},
            bot.session.next_key(),
        )
        bot.bid_plots.add(plot_id)
        bot.balance -= nxt
        _emit(ctx, bot, when, "bid", True, plot_id=plot_id, amount=nxt, value=value)
    me = await ctx.client.get("/me", bot.cookie)
    apply_me(bot, me)
    for holding in bot.holdings:
        plot_id = str(holding.get("plot_id") or "")
        if plot_id not in bot.bid_plots or plot_id in bot.listed:
            continue
        if holding.get("status") not in {None, "owned"}:
            continue
        ask = int(holding.get("value") or 0)
        if ask <= 0:
            continue
        await ctx.client.mutate(
            "POST",
            "/market/listings",
            bot.cookie,
            {"plot_id": plot_id, "ask_price": ask},
            bot.session.next_key(),
        )
        bot.listed.add(plot_id)
        _emit(ctx, bot, when, "list_sale", True, plot_id=plot_id, ask_price=ask)


async def _civic(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if not bot.cookie:
        return
    city_id = ctx.scenario.city_id
    election = await ctx.client.get(f"/city/{city_id}/election", bot.cookie)
    phase = ""
    if isinstance(election, dict):
        phase = str(election.get("phase") or "")
    if phase == "candidacy" and not bot.ran:
        await ctx.client.mutate(
            "POST", f"/city/{city_id}/election/candidacy", bot.cookie, {}, bot.session.next_key()
        )
        bot.ran = True
        _emit(ctx, bot, when, "candidacy", True, phase=phase)
    day = (when.astimezone(ctx.tz).date() - ctx.start_date).days
    if phase == "voting" and not bot.voted and day >= 30:
        await ctx.client.mutate(
            "POST",
            f"/city/{city_id}/election/ballot",
            bot.cookie,
            {"candidate": bot.account_id},
            bot.session.next_key(),
        )
        bot.voted = True
        _emit(ctx, bot, when, "ballot", True)
    council = await ctx.client.get(f"/city/{city_id}/council", bot.cookie)
    members = []
    if isinstance(council, dict):
        members = [
            str(item.get("account_id"))
            for item in (council.get("members") or [])
            if isinstance(item, dict)
        ]
    if bot.account_id not in members or bot.proposed:
        return
    city = await ctx.client.get(f"/world/city/{city_id}")
    if not isinstance(city, dict):
        return
    rules = city.get("rules") or {}
    rate = float(rules.get("property_tax_rate") or 0.006)
    treasury = city.get("treasury_centi")
    if treasury is None:
        metrics = city.get("metrics") if isinstance(city.get("metrics"), dict) else {}
        treasury = int((metrics or {}).get("taxes_collected") or 0) * 30
    members_n = max(1, int(city.get("members") or 1))
    if int(treasury) > members_n * 100_000:
        value = max(0.0, round(rate * 0.8, 5))
        direction = "cut"
    else:
        value = min(0.03, round(rate * 1.25, 5))
        direction = "raise"
    await ctx.client.mutate(
        "POST",
        f"/city/{city_id}/proposals",
        bot.cookie,
        {"lever": "property_tax_rate", "value": value},
        bot.session.next_key(),
    )
    bot.proposed = True
    _emit(
        ctx, bot, when, "propose", True, lever="property_tax_rate", value=value, direction=direction
    )


async def _notices(bot: Bot, ctx: Ctx, when: datetime) -> None:
    if not bot.cookie:
        return
    try:
        notes = await ctx.client.get("/notifications", bot.cookie)
    except ApiError:
        return
    ingest_notices(bot, notes, ctx, when)


def ingest_notices(bot: Bot, notes: Any, ctx: Ctx, when: datetime) -> None:
    if not isinstance(notes, list):
        return
    for note in notes:
        if not isinstance(note, dict):
            continue
        notice_id = str(note.get("id") or "")
        if not notice_id or notice_id in bot.seen:
            continue
        bot.seen.add(notice_id)
        payload = note.get("payload") if isinstance(note.get("payload"), dict) else {}
        _emit(
            ctx,
            bot,
            when,
            "notice",
            True,
            kind=note.get("kind"),
            plot_id=payload.get("plot_id"),
            notice_id=notice_id,
        )


async def _cheapest_rental(
    bot: Bot, ctx: Ctx, *, ceiling: int | None, above: int = 0
) -> dict[str, Any] | None:
    if not bot.cookie:
        return None
    payload = await ctx.client.get(
        "/rentals/search",
        bot.cookie,
        bbox=_bbox(ctx),
        near_work="true",
        max_rent=ceiling,
    )
    items = []
    if isinstance(payload, dict):
        items = [item for item in (payload.get("items") or []) if isinstance(item, dict)]
    items = [item for item in items if int(item.get("rent_per_day") or 0) > above]
    if ceiling is not None:
        items = [item for item in items if int(item.get("rent_per_day") or 0) <= ceiling]
    if not items:
        return None
    items.sort(key=lambda item: (int(item["rent_per_day"]), str(item.get("rental_id"))))
    return items[0]


async def _buyable(bot: Bot, ctx: Ctx) -> list[dict[str, Any]]:
    payload = await ctx.client.get("/market/buyable", bot.cookie, bbox=_bbox(ctx))
    if not isinstance(payload, list):
        return []
    return [item for item in payload if isinstance(item, dict)]


def _bbox(ctx: Ctx) -> str:
    lon = ctx.scenario.center_lon
    lat = ctx.scenario.center_lat
    return f"{lon - 0.08},{lat - 0.05},{lon + 0.08},{lat + 0.05}"


def _value(row: dict[str, Any]) -> int:
    quote = row.get("quote") or {}
    if isinstance(quote, dict) and quote.get("buy") is not None:
        return int(quote["buy"])
    if row.get("value") is not None:
        return int(row["value"])
    return 0


def _dist(row: dict[str, Any], ctx: Ctx) -> float:
    lon = row.get("lon")
    lat = row.get("lat")
    if lon is None or lat is None:
        centroid = row.get("centroid") or [0, 0]
        lon, lat = centroid[0], centroid[1]
    return (float(lon) - ctx.scenario.center_lon) ** 2 + (float(lat) - ctx.scenario.center_lat) ** 2


def _underserved(ctx: Ctx, rng: random.Random) -> str:
    counts = {category: ctx.opened.get(category, 0) for category in CATEGORIES}
    lowest = min(counts.values()) if counts else 0
    tied = sorted(category for category, count in counts.items() if count == lowest)
    if not tied:
        return "cafe"
    return tied[rng.randrange(len(tied))]


def _hill_step(bot: Bot) -> dict[str, Any]:
    if bot.hill_lever == "price":
        index = PRICE_LEVELS.index(bot.price_level) if bot.price_level in PRICE_LEVELS else 1
        nxt = index + bot.hill_sign
        if nxt < 0 or nxt >= len(PRICE_LEVELS):
            bot.hill_sign *= -1
            nxt = index + bot.hill_sign
        bot.hill_lever = "staff"
        if 0 <= nxt < len(PRICE_LEVELS) and PRICE_LEVELS[nxt] != bot.price_level:
            return {"price_level": PRICE_LEVELS[nxt]}
        return {}
    nxt_staff = bot.staff + bot.hill_sign
    if nxt_staff < 1 or nxt_staff > 4:
        bot.hill_sign *= -1
        nxt_staff = bot.staff + bot.hill_sign
    bot.hill_lever = "price"
    if 1 <= nxt_staff <= 4 and nxt_staff != bot.staff:
        return {"staff": nxt_staff}
    return {}


def parse_names(body: Any) -> dict[str, list[str]]:
    from sim.vocab import FALLBACK_ADJECTIVES, FALLBACK_NOUNS

    words: Any = {}
    if isinstance(body, dict):
        words = body.get("words") or body
    adjectives = _ids(words.get("adj") if isinstance(words, dict) else None)
    nouns = _ids(words.get("noun") if isinstance(words, dict) else None)
    return {
        "adj": adjectives or list(FALLBACK_ADJECTIVES),
        "noun": nouns or list(FALLBACK_NOUNS),
    }


def _ids(raw: Any) -> list[str]:
    if isinstance(raw, dict):
        return sorted(str(key) for key in raw)
    if isinstance(raw, list):
        return [str(item) for item in raw]
    return []


def apply_public_config(scenario: Scenario, body: Any) -> None:
    if not isinstance(body, dict):
        return
    features = body.get("features") if isinstance(body.get("features"), dict) else {}
    bounds = None
    if isinstance(features, dict) and isinstance(features.get("sim_bounds"), dict):
        bounds = features["sim_bounds"]
    elif isinstance(body.get("sim_bounds"), dict):
        bounds = body["sim_bounds"]
    if isinstance(bounds, dict):
        if "max_supply_drift_per_day" in bounds:
            scenario.bounds.max_supply_drift_per_day = float(bounds["max_supply_drift_per_day"])
        if "max_npc_share_drop_per_day" in bounds:
            scenario.bounds.max_npc_share_drop_per_day = float(bounds["max_npc_share_drop_per_day"])
    rates = body.get("rate_limits")
    if not isinstance(rates, dict) and isinstance(features, dict):
        rates = features.get("rate_limits")
    if isinstance(rates, dict):
        if "mutate_per_s" in rates:
            scenario.rates.mutate_per_s = float(rates["mutate_per_s"])
        if "mutate_burst" in rates:
            scenario.rates.mutate_burst = float(rates["mutate_burst"])
        if "read_per_s" in rates:
            scenario.rates.read_per_s = float(rates["read_per_s"])
    bankruptcy = body.get("bankruptcy") if isinstance(body.get("bankruptcy"), dict) else {}
    if isinstance(bankruptcy, dict):
        if "grace_days" in bankruptcy:
            scenario.grace_days = int(bankruptcy["grace_days"])
        if "fire_sale_days" in bankruptcy:
            scenario.fire_sale_days = int(bankruptcy["fire_sale_days"])
