"""In-process API and Mailpit used when the real stack is not being driven.

Prices are scaled so a bot can buy inside a month. The live client path is
the same HTTP client; only this server is a stand-in.
"""

from __future__ import annotations

import json
import threading
import uuid
from dataclasses import dataclass, field
from datetime import UTC, date, datetime, timedelta
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any
from urllib.parse import parse_qs, urlparse
from zoneinfo import ZoneInfo

from sim.scenario import Scenario
from sim.timeutil import iso_z
from sim.vocab import CATEGORIES, FALLBACK_ADJECTIVES, FALLBACK_NOUNS

WAGE_CENTI = 10_000
NPC_BASELINE = 200
LTV = 0.7


def _sid(kind: str, value: str) -> str:
    return str(uuid.uuid5(uuid.NAMESPACE_URL, f"terrastead-fixture:{kind}:{value}"))


def _err(status: int, code: str) -> tuple[int, dict[str, Any], dict[str, str]]:
    return status, {"error": {"code": code, "key": f"err.{code}", "params": {}}}, {}


@dataclass
class Plot:
    plot_id: str
    kind: str
    category: str | None
    lon: float
    lat: float
    value: int
    rent_per_day: int
    for_sale: bool
    area_m2: float = 80.0
    owner: str | None = None
    status: str = "npc"


@dataclass
class Auction:
    auction_id: str
    plot_id: str
    kind: str
    min_bid: int
    top_bid: int
    top_bidder: str | None
    ends_on: date
    status: str = "open"
    bids: dict[str, int] = field(default_factory=dict)


@dataclass
class Rental:
    rental_id: str
    plot_id: str
    rent_per_day: int
    area_m2: float
    lon: float
    lat: float
    status: str = "listed"
    tenant: str | None = None
    npc: bool = True
    unit_no: int = 1


@dataclass
class Biz:
    business_id: str
    plot_id: str
    owner: str
    category: str
    name_parts: dict[str, str]
    price_level: str = "standard"
    hours: str = "day"
    staff: int = 1
    status: str = "open"
    series: list[dict[str, int]] = field(default_factory=list)
    profit: int = 0


@dataclass
class Mortgage:
    mortgage_id: str
    plot_id: str
    principal: int
    balance: int
    apr: float
    payment_per_day: int
    missed_days: int = 0
    status: str = "active"


@dataclass
class Account:
    account_id: str
    email: str
    locale: str
    display_name: str = "New Neighbor"
    onboarded: bool = False
    balance: int = 0
    escrow: int = 0
    deposit: int = 0
    housing: str = "homeless"
    home_plot_id: str | None = None
    profession: str = "clerk"
    hobbies: list[str] = field(default_factory=list)
    lon: float = 0.0
    lat: float = 0.0
    rent_per_day: int = 0
    rental_id: str | None = None
    onboard_day: date | None = None
    granted: bool = False
    name_parts: dict[str, str] = field(default_factory=dict)
    mortgages: list[Mortgage] = field(default_factory=list)
    notices: list[dict[str, Any]] = field(default_factory=list)
    choices: dict[str, str] = field(default_factory=dict)
    candidate: bool = False
    voted: bool = False


class World:
    def __init__(self, scenario: Scenario, start: datetime) -> None:
        self.scenario = scenario
        self.tz = ZoneInfo(scenario.tz)
        self.start = start.astimezone(self.tz)
        self.start_date = self.start.date()
        self.game_now = start.astimezone(UTC)
        self.last_completed = self.start_date - timedelta(days=1)
        self.lock = threading.Lock()
        self.mint = 0
        self.burn = 0
        self.treasury = 0
        self.notice_seq = 0
        self.day_wages = 0
        self.day_taxes = 0
        self.day_rent = 0
        self.day_profit = 0
        self.property_tax = 0.006
        self.sales_tax = 0.08
        self.accounts: dict[str, Account] = {}
        self.by_email: dict[str, str] = {}
        self.pending: dict[str, dict[str, Any]] = {}
        self.messages: dict[str, dict[str, Any]] = {}
        self.plots: dict[str, Plot] = {}
        self.auctions: dict[str, Auction] = {}
        self.rentals: dict[str, Rental] = {}
        self.businesses: dict[str, Biz] = {}
        self.listings: dict[str, int] = {}
        self.proposals: list[dict[str, Any]] = []
        self.council: list[str] = []
        self.idem: dict[tuple[str, str], tuple[int, Any]] = {}
        self._build_plots()

    @property
    def supply(self) -> int:
        return self.mint - self.burn

    def advance_to(self, moment: datetime) -> None:
        with self.lock:
            self._advance(moment.astimezone(UTC))

    def _advance(self, moment: datetime) -> None:
        current = moment.astimezone(self.tz).date()
        while True:
            nxt = self.last_completed + timedelta(days=1)
            if nxt >= current:
                break
            self._tick(nxt)
            self.last_completed = nxt
        self.game_now = moment

    def _tick(self, day: date) -> None:
        self.day_wages = 0
        self.day_taxes = 0
        self.day_rent = 0
        self.day_profit = 0
        index = (day - self.start_date).days
        peers: dict[str, int] = {}
        for biz in self.businesses.values():
            if biz.status == "open":
                peers[biz.category] = peers.get(biz.category, 0) + 1
        for account in sorted(self.accounts.values(), key=lambda item: item.account_id):
            if not account.onboarded:
                continue
            account.balance += WAGE_CENTI
            self.mint += WAGE_CENTI
            self.day_wages += WAGE_CENTI
            self._charge_rent(account)
            self._charge_property(account)
            self._run_businesses(account, peers, index)
        self._settle_auctions(day)
        if index == 9:
            self._seat()

    def _charge_rent(self, account: Account) -> None:
        if account.housing != "renter" or account.rent_per_day <= 0:
            return
        due = account.rent_per_day
        if account.balance < due:
            self._notify(account, "rent_due_failed", {"amount": due})
            return
        account.balance -= due
        self.burn += due
        self.day_rent += due

    def _charge_property(self, account: Account) -> None:
        for plot in self._owned(account.account_id):
            tax = max(1, int(plot.value * self.property_tax / 365))
            upkeep = max(1, int(plot.value * 0.01 / 365))
            if account.balance >= tax:
                account.balance -= tax
                self.treasury += tax
                self.day_taxes += tax
            else:
                self._notify(account, "tax_arrears", {"plot_id": plot.plot_id, "amount": tax})
            if account.balance >= upkeep:
                account.balance -= upkeep
                self.burn += upkeep
        for mortgage in account.mortgages:
            if mortgage.status != "active":
                continue
            pay = mortgage.payment_per_day
            if account.balance >= pay:
                account.balance -= pay
                self.burn += pay
                mortgage.balance = max(0, mortgage.balance - max(1, pay // 2))
            else:
                mortgage.missed_days += 1
                self._notify(
                    account,
                    "mortgage_missed",
                    {"mortgage_id": mortgage.mortgage_id, "missed_days": mortgage.missed_days},
                )

    def _run_businesses(self, account: Account, peers: dict[str, int], index: int) -> None:
        for biz in self.businesses.values():
            if biz.owner != account.account_id or biz.status != "open":
                continue
            count = max(1, peers.get(biz.category, 1))
            competition = 1.0 / (1.0 + 0.25 * (count - 1))
            mult = {"budget": 0.9, "standard": 1.0, "premium": 1.05}.get(biz.price_level, 1.0)
            revenue = int(20_000 * competition * mult)
            costs = int(revenue * 0.4) + biz.staff * 2_000
            account.balance += revenue
            self.mint += revenue
            paid = min(account.balance, costs)
            account.balance -= paid
            self.burn += paid
            profit = revenue - costs
            biz.profit += profit
            self.day_profit += profit
            biz.series.append({"day": index, "revenue": revenue, "costs": costs})

    def _settle_auctions(self, day: date) -> None:
        for auction in list(self.auctions.values()):
            if auction.status != "open" or auction.ends_on > day:
                continue
            auction.status = "settled"
            winner_id = auction.top_bidder
            for bidder, amount in list(auction.bids.items()):
                bidder_acc = self.accounts.get(bidder)
                if bidder_acc is None:
                    continue
                bidder_acc.escrow = max(0, bidder_acc.escrow - amount)
                if bidder != winner_id:
                    bidder_acc.balance += amount
                    self._notify(
                        bidder_acc,
                        "auction_lost",
                        {"auction_id": auction.auction_id, "plot_id": auction.plot_id},
                    )
            if winner_id and winner_id in self.accounts:
                winner = self.accounts[winner_id]
                self.burn += auction.top_bid
                plot = self.plots[auction.plot_id]
                plot.owner = winner_id
                plot.status = "owned"
                plot.for_sale = False
                self._notify(
                    winner,
                    "auction_won",
                    {
                        "auction_id": auction.auction_id,
                        "plot_id": auction.plot_id,
                        "price": auction.top_bid,
                    },
                )

    def _seat(self) -> None:
        members = [account.account_id for account in self.accounts.values() if account.onboarded]
        size = min(15, max(3, len(members) // 20))
        candidates = sorted(
            account.account_id for account in self.accounts.values() if account.candidate
        )
        self.council = candidates[:size]

    def _build_plots(self) -> None:
        rng_lon = self.scenario.center_lon
        rng_lat = self.scenario.center_lat
        for index in range(180):
            rent = 3_000 if index < 140 else 4_500 if index < 160 else 6_000
            plot = self._plot(
                f"rent-{index}",
                "residential",
                None,
                rng_lon,
                rng_lat,
                index,
                value=90_000,
                rent=rent,
                for_sale=False,
            )
            rental_id = _sid("rental", plot.plot_id)
            self.rentals[rental_id] = Rental(
                rental_id=rental_id,
                plot_id=plot.plot_id,
                rent_per_day=plot.rent_per_day,
                area_m2=55.0,
                lon=plot.lon,
                lat=plot.lat,
                npc=True,
            )
        for index in range(20):
            self._plot(
                f"cheap-{index}",
                "residential",
                None,
                rng_lon,
                rng_lat,
                200 + index,
                120_000,
                3_000,
                True,
            )
        for index in range(40):
            self._plot(
                f"mid-{index}",
                "residential",
                None,
                rng_lon,
                rng_lat,
                300 + index,
                600_000,
                4_500,
                True,
            )
        for index in range(50):
            category = CATEGORIES[index % len(CATEGORIES)]
            self._plot(
                f"shop-{index}",
                "commercial",
                category,
                rng_lon,
                rng_lat,
                400 + index,
                400_000,
                0,
                True,
            )
        for index in range(8):
            plot = self._plot(
                f"auc-{index}",
                "residential",
                None,
                rng_lon,
                rng_lat,
                500 + index,
                200_000,
                3_000,
                False,
            )
            plot.status = "bankrupt"
            auction_id = _sid("auction", plot.plot_id)
            self.auctions[auction_id] = Auction(
                auction_id=auction_id,
                plot_id=plot.plot_id,
                kind="fire_sale",
                min_bid=80_000,
                top_bid=0,
                top_bidder=None,
                ends_on=self.start_date + timedelta(days=4),
            )

    def _plot(
        self,
        key: str,
        kind: str,
        category: str | None,
        lon0: float,
        lat0: float,
        index: int,
        value: int,
        rent: int,
        for_sale: bool,
    ) -> Plot:
        plot = Plot(
            plot_id=f"w{1000 + index}",
            kind=kind,
            category=category,
            lon=lon0 + ((index % 17) - 8) * 0.0015,
            lat=lat0 + ((index % 13) - 6) * 0.0012,
            value=value,
            rent_per_day=rent,
            for_sale=for_sale,
        )
        self.plots[plot.plot_id] = plot
        return plot

    def _owned(self, account_id: str) -> list[Plot]:
        return sorted(
            (
                plot
                for plot in self.plots.values()
                if plot.owner == account_id and plot.status == "owned"
            ),
            key=lambda plot: plot.plot_id,
        )

    def _notify(self, account: Account, kind: str, payload: dict[str, Any]) -> None:
        self.notice_seq += 1
        account.notices.append(
            {
                "id": _sid("notice", str(self.notice_seq)),
                "kind": kind,
                "payload": payload,
                "created_at": iso_z(self.game_now),
                "read_at": None,
            }
        )

    def _day_index(self) -> int:
        return (self.game_now.astimezone(self.tz).date() - self.start_date).days

    def _phase(self) -> str:
        day = self._day_index()
        if 1 <= day <= 6:
            return "candidacy"
        if 7 <= day <= 9:
            return "voting"
        if day >= 10:
            return "closed"
        return "notice"

    def metrics(self) -> dict[str, Any]:
        open_auctions = sum(1 for auction in self.auctions.values() if auction.status == "open")
        bankrupt = sum(1 for plot in self.plots.values() if plot.status == "bankrupt")
        peers: dict[str, int] = {}
        for biz in self.businesses.values():
            if biz.status == "open":
                peers[biz.category] = peers.get(biz.category, 0) + 1
        share = {
            category: NPC_BASELINE / (NPC_BASELINE + peers.get(category, 0))
            for category in CATEGORIES
        }
        members = sum(1 for account in self.accounts.values() if account.onboarded)
        return {
            "members": members,
            "avatars_present": members,
            "price_index": 1.0,
            "wage_index": 1.0,
            "wages_paid": self.day_wages,
            "npc_spend_at_players": 0,
            "player_spend_at_npc": self.day_rent,
            "player_spend_at_players": 0,
            "rent_paid": self.day_rent,
            "taxes_collected": self.day_taxes,
            "upkeep": 0,
            "repairs": 0,
            "business_count": sum(1 for biz in self.businesses.values() if biz.status == "open"),
            "business_profit_total": self.day_profit,
            "listings": len(self.listings),
            "auctions_open": open_auctions,
            "vacancy_rate": 0.05,
            "bankrupt_plots": bankrupt,
            "npc_share_by_category": share,
            "treasury_centi": self.treasury,
        }

    def export_account(self, account_id: str) -> dict[str, Any] | None:
        with self.lock:
            account = self.accounts.get(account_id)
            if account is None:
                return None
            return self._me(account, rich=True)

    def observation(self) -> dict[str, Any]:
        with self.lock:
            return {"metrics": self.metrics(), "supply": self.supply}

    def handle(
        self,
        method: str,
        path: str,
        query: dict[str, list[str]],
        body: dict[str, Any],
        headers: dict[str, str],
    ) -> tuple[int, Any, dict[str, str]]:
        with self.lock:
            return self._handle(method, path, query, body, headers)

    def _handle(
        self,
        method: str,
        path: str,
        query: dict[str, list[str]],
        body: dict[str, Any],
        headers: dict[str, str],
    ) -> tuple[int, Any, dict[str, str]]:
        if path.startswith("/mailpit/"):
            return self._mail(method, path[len("/mailpit") :])
        if path == "/metrics":
            return (
                200,
                f"# TYPE terra_coin_supply_centi gauge\nterra_coin_supply_centi {self.supply}\n",
                {"content-type": "text/plain"},
            )
        if path == "/world/snap/index.json":
            metrics = self.metrics()
            return (
                200,
                {
                    "hour": iso_z(self.game_now),
                    "cities": [
                        {
                            "city_id": self.scenario.city_id,
                            "name": self.scenario.city_name,
                            "members": metrics["members"],
                            "lon": self.scenario.center_lon,
                            "lat": self.scenario.center_lat,
                            "updated_hour": iso_z(self.game_now),
                        }
                    ],
                },
                {},
            )
        if path.startswith("/world/snap/city/"):
            return (
                200,
                {
                    "city_id": self.scenario.city_id,
                    "hour": iso_z(self.game_now),
                    "metrics": self.metrics(),
                },
                {},
            )
        if not path.startswith("/api/v1"):
            return _err(404, "not_found")
        rel = path[len("/api/v1") :]
        if rel == "/health":
            return (
                200,
                {
                    "status": "ok",
                    "db": "ok",
                    "nats": "ok",
                    "config_version": 1,
                    "clock": {
                        "acceleration": self.scenario.tick_acceleration,
                        "epoch": iso_z(self.start.astimezone(UTC)),
                    },
                },
                {},
            )
        if rel == "/config/public":
            bounds = {
                "max_supply_drift_per_day": self.scenario.bounds.max_supply_drift_per_day,
                "max_npc_share_drop_per_day": self.scenario.bounds.max_npc_share_drop_per_day,
            }
            rates = {
                "mutate_per_s": self.scenario.rates.mutate_per_s,
                "mutate_burst": self.scenario.rates.mutate_burst,
                "read_per_s": self.scenario.rates.read_per_s,
            }
            return (
                200,
                {
                    "features": {"sim_bounds": bounds, "rate_limits": rates},
                    "sim_bounds": bounds,
                    "rate_limits": rates,
                    "categories": list(CATEGORIES),
                    "price_levels": {"budget": 0.8, "standard": 1.0, "premium": 1.3},
                    "bankruptcy": {
                        "grace_days": self.scenario.grace_days,
                        "fire_sale_days": self.scenario.fire_sale_days,
                    },
                },
                {},
            )
        if rel == "/names":
            return (
                200,
                {
                    "words": {
                        "adj": {word: word.title() for word in FALLBACK_ADJECTIVES},
                        "noun": {word: word.title() for word in FALLBACK_NOUNS},
                    }
                },
                {},
            )
        if rel == "/professions":
            profs = sorted(
                {p for spec in self.scenario.archetypes.values() for p in spec.professions}
            )
            return 200, [{"id": prof, "workplaces": ["office"]} for prof in profs], {}
        if rel.startswith("/world/"):
            return self._world(rel, query)
        public_auth = rel.startswith("/auth/")
        account: Account | None = None
        if not public_auth:
            cookie = _cookie(headers)
            account = self.accounts.get(cookie or "")
            if account is None:
                return _err(401, "unauthorized")
        if method in {"POST", "PATCH", "DELETE"} and not public_auth:
            if headers.get("x-terra-csrf") != "1":
                return _err(403, "forbidden")
            idem = headers.get("idempotency-key")
            if not idem:
                return _err(400, "validation")
            assert account is not None
            cached = self.idem.get((account.account_id, idem))
            if cached is not None:
                status, payload = cached
                return status, payload, {}
            status, payload, extra = self._mutate(account, method, rel, body)
            self.idem[(account.account_id, idem)] = (status, payload)
            return status, payload, extra
        if public_auth:
            return self._auth(method, rel, query, body)
        assert account is not None
        return self._read(account, rel, query)

    def _mail(self, method: str, path: str) -> tuple[int, Any, dict[str, str]]:
        if method == "GET" and path.startswith("/api/v1/messages"):
            messages = [
                {
                    "ID": message["ID"],
                    "To": [{"Address": message["email"]}],
                    "Snippet": "sign in",
                    "Created": message["created"],
                }
                for message in self.messages.values()
            ]
            return 200, {"messages": messages, "total": len(messages)}, {}
        prefix = "/api/v1/message/"
        if method == "GET" and path.startswith(prefix):
            message = self.messages.get(path[len(prefix) :])
            if message is None:
                return _err(404, "not_found")
            return 200, message, {}
        return _err(404, "not_found")

    def _auth(
        self, method: str, rel: str, query: dict[str, list[str]], body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        if method == "POST" and rel == "/auth/magic-link":
            email = str(body.get("email") or "").lower()
            if not email:
                return _err(400, "validation")
            token = _sid("token", email)
            self.pending[token] = {
                "email": email,
                "locale": body.get("locale") or "en",
                "used": False,
            }
            message_id = _sid("mail", email)
            link = f"http://localhost:8091/api/v1/auth/callback?token={token}"
            self.messages[message_id] = {
                "ID": message_id,
                "email": email,
                "Text": f"Sign in: {link}\n",
                "HTML": f'<a href="{link}">sign in</a>',
                "created": iso_z(self.game_now),
            }
            return 204, None, {}
        if method == "GET" and rel == "/auth/callback":
            token = _q(query, "token") or ""
            pending = self.pending.get(token)
            if pending is None or pending["used"]:
                return _err(400, "validation")
            pending["used"] = True
            email = str(pending["email"])
            account_id = self.by_email.get(email)
            if account_id is None:
                account_id = _sid("account", email)
                account = Account(account_id=account_id, email=email, locale=str(pending["locale"]))
                self.accounts[account_id] = account
                self.by_email[email] = account_id
            return (
                302,
                None,
                {"Location": "/", "Set-Cookie": f"terra_session={account_id}; Path=/; HttpOnly"},
            )
        return _err(404, "not_found")

    def _world(self, rel: str, query: dict[str, list[str]]) -> tuple[int, Any, dict[str, str]]:
        if rel.startswith("/world/city/"):
            city_id = rel.split("/")[-1]
            if str(self.scenario.city_id) != city_id:
                return _err(404, "not_found")
            return 200, self._city(), {}
        if rel == "/world/city-at":
            return 200, self._city(), {}
        if rel.startswith("/world/plot/"):
            plot = self.plots.get(rel.split("/")[-1])
            if plot is None:
                return _err(404, "not_found")
            return 200, self._plot_json(plot), {}
        return _err(404, "not_found")

    def _city(self) -> dict[str, Any]:
        metrics = self.metrics()
        return {
            "city_id": self.scenario.city_id,
            "name": self.scenario.city_name,
            "names": {"en": self.scenario.city_name},
            "country": self.scenario.country,
            "tz": self.scenario.tz,
            "population": 1686000,
            "members": metrics["members"],
            "rules": {
                "property_tax_rate": self.property_tax,
                "sales_tax_rate": self.sales_tax,
                "zoning": {},
                "inactivity_n": 5,
                "budget": {"parks": 0.3, "roads": 0.4, "buses": 0.3},
            },
            "council": [{"account_id": account_id} for account_id in self.council],
            "npc_council": not self.council,
            "price_index": 1.0,
            "local_time": iso_z(self.game_now),
            "treasury_centi": self.treasury,
            "metrics": metrics,
        }

    def _read(
        self, account: Account, rel: str, query: dict[str, list[str]]
    ) -> tuple[int, Any, dict[str, str]]:
        if rel == "/me":
            return 200, self._me(account, rich=True), {}
        if rel == "/market/buyable":
            return 200, self._buyable(query), {}
        if rel.startswith("/market/quote/"):
            plot = self.plots.get(rel.split("/")[-1])
            if plot is None:
                return _err(404, "not_found")
            return 200, self._quote(plot), {}
        if rel == "/auctions":
            return 200, self._auction_list(), {}
        if rel == "/rentals/search":
            return 200, self._rentals(query), {}
        if rel == "/rentals/mine":
            return 200, {"as_tenant": None, "as_landlord": []}, {}
        if rel == "/holdings":
            return 200, [self._holding_json(plot) for plot in self._owned(account.account_id)], {}
        if rel == "/bank/mortgages":
            return 200, [self._mortgage_json(item) for item in account.mortgages], {}
        if rel == "/notifications":
            return 200, account.notices, {}
        if rel == "/avatar/choices":
            return 200, self._choice_slots(account), {}
        if rel.startswith("/business/"):
            biz = self.businesses.get(rel.split("/")[-1])
            if biz is None:
                return _err(404, "not_found")
            return 200, self._biz_json(biz), {}
        city_id = str(self.scenario.city_id)
        if rel == f"/city/{city_id}/council":
            return (
                200,
                {
                    "members": [
                        {
                            "account_id": item,
                            "display_name": self.accounts[item].display_name,
                            "since": iso_z(self.game_now),
                            "missed_votes": 0,
                        }
                        for item in self.council
                        if item in self.accounts
                    ],
                    "npc_council": not self.council,
                    "inactivity_n": 5,
                },
                {},
            )
        if rel == f"/city/{city_id}/proposals":
            return 200, self.proposals, {}
        if rel == f"/city/{city_id}/election":
            return 200, self._election(account), {}
        return _err(404, "not_found")

    def _mutate(
        self, account: Account, method: str, rel: str, body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        if method == "POST" and rel == "/onboarding":
            return self._onboard(account, body)
        if method == "POST" and rel == "/market/buy":
            return self._buy(account, body)
        if method == "POST" and rel == "/market/listings":
            return self._list_sale(account, body)
        if method == "POST" and rel == "/rentals/rent":
            return self._rent(account, body)
        if method == "POST" and rel == "/rentals/list":
            return self._list_rental(account, body)
        if method == "POST" and rel.startswith("/auctions/") and rel.endswith("/bids"):
            auction_id = rel.split("/")[2]
            return self._bid(account, auction_id, body)
        if method == "POST" and rel == "/business":
            return self._open_business(account, body)
        if method == "PATCH" and rel.startswith("/business/"):
            return self._patch_business(account, rel.split("/")[-1], body)
        if method == "POST" and rel.startswith("/avatar/choices/"):
            return self._choose(account, rel.split("/")[-1], body)
        city = str(self.scenario.city_id)
        if method == "POST" and rel == f"/city/{city}/election/candidacy":
            return self._candidacy(account)
        if method == "POST" and rel == f"/city/{city}/election/ballot":
            return self._ballot(account, body)
        if method == "POST" and rel == f"/city/{city}/proposals":
            return self._propose(account, body)
        return _err(404, "not_found")

    def _onboard(self, account: Account, body: dict[str, Any]) -> tuple[int, Any, dict[str, str]]:
        if account.onboarded:
            return _err(409, "conflict")
        parts = body.get("name_parts") or {}
        adj = str(parts.get("adj") or "quiet")
        noun = str(parts.get("noun") or "river")
        account.name_parts = {"adj": adj, "noun": noun}
        account.display_name = f"{adj.title()} {noun.title()}"
        account.profession = str(body.get("profession") or "clerk")
        hobbies = body.get("hobbies") or []
        account.hobbies = [str(item) for item in hobbies][:3]
        account.lon = float(body.get("lon") or self.scenario.center_lon)
        account.lat = float(body.get("lat") or self.scenario.center_lat)
        home = body.get("home") or {"type": "homeless"}
        kind = str(home.get("type") or "homeless")
        if kind == "rent":
            rental = self.rentals.get(str(home.get("rental_id") or ""))
            if rental is None or rental.status != "listed":
                return _err(409, "conflict")
        if not account.granted:
            account.balance += self.scenario.starter_grant_centi
            self.mint += self.scenario.starter_grant_centi
            account.granted = True
        if kind == "rent":
            rental = self.rentals[str(home.get("rental_id"))]
            self._occupy(account, rental)
        elif kind == "buy":
            status, payload, extra = self._buy(
                account,
                {
                    "plot_id": home.get("plot_id"),
                    "max_price": 10**12,
                    "mortgage": bool(home.get("mortgage")),
                },
            )
            if status >= 400:
                return status, payload, extra
            account.housing = "owner"
            account.home_plot_id = str(home.get("plot_id"))
        else:
            account.housing = "homeless"
            account.home_plot_id = None
        account.onboarded = True
        account.onboard_day = self.game_now.astimezone(self.tz).date()
        return 200, self._me(account, rich=True), {}

    def _occupy(self, account: Account, rental: Rental) -> None:
        if account.rental_id and account.rental_id in self.rentals:
            previous = self.rentals[account.rental_id]
            previous.status = "listed"
            previous.tenant = None
        rental.status = "occupied"
        rental.tenant = account.account_id
        account.housing = "renter"
        account.home_plot_id = rental.plot_id
        account.rental_id = rental.rental_id
        account.rent_per_day = rental.rent_per_day

    def _buy(self, account: Account, body: dict[str, Any]) -> tuple[int, Any, dict[str, str]]:
        plot = self.plots.get(str(body.get("plot_id") or ""))
        if plot is None:
            return _err(404, "not_found")
        if plot.owner is not None or not plot.for_sale or plot.status != "npc":
            return _err(409, "not_for_sale")
        price = plot.value
        if price > int(body.get("max_price") or 0):
            return _err(409, "price_changed")
        mortgage = bool(body.get("mortgage"))
        principal = int(price * LTV) if mortgage else 0
        down = price - principal
        if account.balance < down:
            return _err(409, "insufficient_funds")
        account.balance -= down
        self.burn += down
        plot.owner = account.account_id
        plot.status = "owned"
        plot.for_sale = False
        if principal:
            payment = max(1, int(principal * 0.095 / 365))
            account.mortgages.append(
                Mortgage(
                    mortgage_id=_sid("mortgage", plot.plot_id),
                    plot_id=plot.plot_id,
                    principal=principal,
                    balance=principal,
                    apr=0.095,
                    payment_per_day=payment,
                )
            )
        return 200, self._plot_json(plot), {}

    def _list_sale(self, account: Account, body: dict[str, Any]) -> tuple[int, Any, dict[str, str]]:
        plot = self.plots.get(str(body.get("plot_id") or ""))
        if plot is None or plot.owner != account.account_id:
            return _err(409, "not_owner")
        ask = int(body.get("ask_price") or 0)
        if ask <= 0 or abs(ask - plot.value) > 0.5 * plot.value:
            return _err(400, "validation")
        self.listings[plot.plot_id] = ask
        return 200, self._plot_json(plot), {}

    def _rent(self, account: Account, body: dict[str, Any]) -> tuple[int, Any, dict[str, str]]:
        rental_id = str(body.get("rental_id") or "")
        rental = self.rentals.get(rental_id)
        if rental is None:
            plot_id = str(body.get("plot_id") or "")
            rental = next(
                (
                    item
                    for item in self.rentals.values()
                    if item.plot_id == plot_id and item.status == "listed"
                ),
                None,
            )
        if rental is None or rental.status != "listed":
            return _err(409, "conflict")
        self._occupy(account, rental)
        return 200, self._me(account, rich=True), {}

    def _list_rental(
        self, account: Account, body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        plot = self.plots.get(str(body.get("plot_id") or ""))
        if plot is None or plot.owner != account.account_id:
            return _err(409, "not_owner")
        if plot.plot_id == account.home_plot_id:
            return _err(409, "conflict")
        rent = int(body.get("rent_per_day") or 0)
        guide = plot.rent_per_day or max(1, int(plot.value * 0.055 / 365))
        if guide and abs(rent - guide) > 0.5 * guide:
            return _err(400, "validation")
        rental_id = _sid("listed", plot.plot_id)
        self.rentals[rental_id] = Rental(
            rental_id=rental_id,
            plot_id=plot.plot_id,
            rent_per_day=rent,
            area_m2=60.0,
            lon=plot.lon,
            lat=plot.lat,
            npc=False,
        )
        return 200, {"rental_ids": [rental_id]}, {}

    def _bid(
        self, account: Account, auction_id: str, body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        auction = self.auctions.get(auction_id)
        if auction is None:
            return _err(404, "not_found")
        if auction.status != "open":
            return _err(409, "auction_closed")
        amount = int(body.get("amount") or 0)
        floor = (
            auction.min_bid
            if auction.top_bid <= 0
            else max(auction.min_bid, int(auction.top_bid * 1.01) + 100)
        )
        if auction.top_bidder == account.account_id:
            floor = auction.top_bid
        if amount < floor and auction.top_bidder != account.account_id:
            return _err(409, "bid_too_low")
        previous = auction.bids.get(account.account_id, 0)
        need = amount - previous
        if need > account.balance:
            return _err(409, "insufficient_funds")
        account.balance -= need
        account.escrow += need
        auction.bids[account.account_id] = amount
        if amount >= auction.top_bid:
            auction.top_bid = amount
            auction.top_bidder = account.account_id
        return (
            200,
            {
                "auction_id": auction.auction_id,
                "my_bid": amount,
                "top_bid": auction.top_bid,
                "ends_at": iso_z(
                    datetime.combine(auction.ends_on, datetime.min.time(), tzinfo=self.tz)
                ),
            },
            {},
        )

    def _open_business(
        self, account: Account, body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        if account.housing == "homeless":
            return _err(409, "homeless_restriction")
        plot = self.plots.get(str(body.get("plot_id") or ""))
        if plot is None or plot.owner != account.account_id:
            return _err(409, "not_owner")
        category = str(body.get("category") or "cafe")
        if category not in CATEGORIES:
            return _err(400, "validation")
        business_id = _sid("biz", f"{account.account_id}:{plot.plot_id}:{category}")
        if business_id in self.businesses:
            return 200, self._biz_json(self.businesses[business_id]), {}
        biz = Biz(
            business_id=business_id,
            plot_id=plot.plot_id,
            owner=account.account_id,
            category=category,
            name_parts=dict(body.get("name_parts") or {}),
        )
        self.businesses[business_id] = biz
        return 200, self._biz_json(biz), {}

    def _patch_business(
        self, account: Account, business_id: str, body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        biz = self.businesses.get(business_id)
        if biz is None or biz.owner != account.account_id:
            return _err(404, "not_found")
        if "price_level" in body:
            level = str(body["price_level"])
            if level not in {"budget", "standard", "premium"}:
                return _err(400, "validation")
            biz.price_level = level
        if "staff" in body:
            biz.staff = max(1, min(4, int(body["staff"])))
        if "hours" in body:
            biz.hours = str(body["hours"])
        payload = self._biz_json(biz)
        payload["effective_from"] = iso_z(self.game_now + timedelta(hours=1))
        return 200, payload, {}

    def _choose(
        self, account: Account, slot: str, body: dict[str, Any]
    ) -> tuple[int, Any, dict[str, str]]:
        option = str(body.get("option_id") or "")
        if slot not in {"morning", "evening"} or not option:
            return _err(400, "validation")
        account.choices[slot] = option
        return 200, {"slot": slot, "chosen": option}, {}

    def _candidacy(self, account: Account) -> tuple[int, Any, dict[str, str]]:
        if not account.onboarded:
            return _err(409, "not_member")
        if self._phase() != "candidacy":
            return _err(409, "phase")
        account.candidate = True
        return 204, None, {}

    def _ballot(self, account: Account, body: dict[str, Any]) -> tuple[int, Any, dict[str, str]]:
        if self._phase() != "voting":
            return _err(409, "phase")
        if account.onboard_day is None:
            return _err(409, "not_member")
        resident = (self.game_now.astimezone(self.tz).date() - account.onboard_day).days
        if resident < 30:
            return _err(409, "not_member")
        account.voted = True
        return 204, None, {}

    def _propose(self, account: Account, body: dict[str, Any]) -> tuple[int, Any, dict[str, str]]:
        if account.account_id not in self.council:
            return _err(409, "not_council")
        if any(item["status"] == "open" for item in self.proposals):
            return _err(409, "conflict")
        lever = str(body.get("lever") or "")
        if lever not in {"property_tax_rate", "sales_tax_rate"}:
            return _err(400, "validation")
        value = float(body.get("value"))
        ceiling = 0.03 if lever == "property_tax_rate" else 0.25
        if value < 0 or value > ceiling:
            return _err(400, "validation")
        proposal = {
            "proposal_id": _sid("proposal", f"{account.account_id}:{lever}:{value}"),
            "city_id": self.scenario.city_id,
            "proposer": {"account_id": account.account_id, "display_name": account.display_name},
            "lever": lever,
            "value": value,
            "status": "open",
            "opens_at": iso_z(self.game_now),
            "closes_at": iso_z(self.game_now + timedelta(days=3)),
            "yes": 1,
            "no": 0,
            "council_size": len(self.council),
            "my_vote": True,
        }
        self.proposals.append(proposal)
        if lever == "property_tax_rate":
            self.property_tax = value
        else:
            self.sales_tax = value
        return 200, proposal, {}

    def _buyable(self, query: dict[str, list[str]]) -> list[dict[str, Any]]:
        max_price = _q(query, "max_price")
        cap = int(max_price) if max_price else 10**15
        rows = []
        for plot in self.plots.values():
            if not plot.for_sale or plot.owner is not None or plot.status != "npc":
                continue
            if plot.kind == "civic" or plot.value > cap:
                continue
            rows.append(plot)
        rows.sort(key=lambda plot: (plot.value, plot.plot_id))
        # The player API caps this at 50. The fixture catalogue is small and
        # every for-sale plot is returned so each archetype can see one.
        return [self._buyable_json(plot) for plot in rows]

    def _auction_list(self) -> list[dict[str, Any]]:
        rows = []
        for auction in self.auctions.values():
            if auction.status != "open":
                continue
            plot = self.plots[auction.plot_id]
            rows.append(
                {
                    "auction_id": auction.auction_id,
                    "plot_id": auction.plot_id,
                    "kind": auction.kind,
                    "min_bid": auction.min_bid,
                    "top_bid": auction.top_bid,
                    "ends_at": iso_z(
                        datetime.combine(auction.ends_on, datetime.min.time(), tzinfo=self.tz)
                    ),
                    "lon": plot.lon,
                    "lat": plot.lat,
                    "value": plot.value,
                }
            )
        rows.sort(key=lambda item: item["auction_id"])
        return rows

    def _rentals(self, query: dict[str, list[str]]) -> dict[str, Any]:
        max_rent = _q(query, "max_rent")
        cap = int(max_rent) if max_rent else 10**15
        items = []
        for rental in self.rentals.values():
            if rental.status != "listed" or rental.rent_per_day > cap:
                continue
            items.append(
                {
                    "rental_id": rental.rental_id,
                    "plot_id": rental.plot_id,
                    "unit_no": rental.unit_no,
                    "lon": rental.lon,
                    "lat": rental.lat,
                    "rent_per_day": rental.rent_per_day,
                    "area_m2": rental.area_m2,
                    "npc": rental.npc,
                }
            )
        items.sort(key=lambda item: (item["rent_per_day"], item["rental_id"]))
        return {"clusters": None, "items": items[:160]}

    def _choice_slots(self, account: Account) -> list[dict[str, Any]]:
        options = []
        for index, category in enumerate(("cafe", "restaurant", "park")):
            options.append(
                {
                    "id": f"n{account.account_id[-4:]}-{index}",
                    "kind": "place",
                    "name": category,
                    "category": category,
                    "distance_m": 100 + index * 40,
                    "familiarity": "new",
                    "lon": self.scenario.center_lon,
                    "lat": self.scenario.center_lat,
                }
            )
        return [
            {"slot": "morning", "options": options, "chosen": account.choices.get("morning")},
            {"slot": "evening", "options": options, "chosen": account.choices.get("evening")},
        ]

    def _election(self, account: Account) -> dict[str, Any]:
        return {
            "election_id": _sid("election", str(self.scenario.city_id)),
            "phase": self._phase(),
            "notice_at": iso_z(self.start.astimezone(UTC)),
            "candidacy_at": iso_z(self.start.astimezone(UTC) + timedelta(days=1)),
            "voting_at": iso_z(self.start.astimezone(UTC) + timedelta(days=7)),
            "closes_at": iso_z(self.start.astimezone(UTC) + timedelta(days=10)),
            "candidates": [
                {"account_id": item.account_id, "display_name": item.display_name}
                for item in self.accounts.values()
                if item.candidate
            ],
            "my_ballot": account.account_id if account.voted else None,
        }

    def _me(self, account: Account, *, rich: bool) -> dict[str, Any]:
        holdings = [self._holding_json(plot) for plot in self._owned(account.account_id)]
        businesses = []
        debt = sum(item.balance for item in account.mortgages if item.status == "active")
        for biz in self.businesses.values():
            if biz.owner != account.account_id:
                continue
            row: dict[str, Any] = {
                "business_id": biz.business_id,
                "plot_id": biz.plot_id,
                "category": biz.category,
            }
            if rich:
                row["profit_centi"] = biz.profit
            businesses.append(row)
        me: dict[str, Any] = {
            "account": {
                "account_id": account.account_id,
                "display_name": account.display_name,
                "locale": account.locale,
                "created_at": iso_z(self.start.astimezone(UTC)),
            },
            "onboarded": account.onboarded,
            "wallet": {
                "balance": account.balance,
                "escrow": account.escrow,
                "deposit": account.deposit,
            },
            "avatar": {
                "city_id": self.scenario.city_id,
                "lon": account.lon,
                "lat": account.lat,
                "housing": account.housing,
                "home_plot_id": account.home_plot_id,
                "profession": account.profession,
                "seniority": "junior",
                "needs": {"food": 80, "rest": 80, "fun": 80},
                "mood": "content",
                "hobbies": account.hobbies,
                "activity": {},
                "travel": None,
            },
            "holdings": holdings,
            "businesses": businesses,
            "away_summary": None,
        }
        if rich:
            me["mortgage_debt"] = debt
            me["notices"] = account.notices
        return me

    def _plot_json(self, plot: Plot) -> dict[str, Any]:
        return {
            "plot_id": plot.plot_id,
            "city_id": self.scenario.city_id,
            "kind": plot.kind,
            "status": plot.status if plot.owner or plot.status == "bankrupt" else "npc",
            "category": plot.category,
            "area_m2": plot.area_m2,
            "value": plot.value,
            "lon": plot.lon,
            "lat": plot.lat,
            "quote": self._quote(plot),
            "owner": {"account_id": plot.owner} if plot.owner else None,
            "listing": {"ask_price": self.listings[plot.plot_id]}
            if plot.plot_id in self.listings
            else None,
        }

    def _buyable_json(self, plot: Plot) -> dict[str, Any]:
        return {
            "plot_id": plot.plot_id,
            "kind": plot.kind,
            "category": plot.category,
            "lon": plot.lon,
            "lat": plot.lat,
            "centroid": [plot.lon, plot.lat],
            "value": plot.value,
            "area_m2": plot.area_m2,
            "quote": {
                "buy": plot.value,
                "sell_back": int(plot.value * 0.85),
                "rent_per_day": plot.rent_per_day,
            },
        }

    def _quote(self, plot: Plot) -> dict[str, Any]:
        principal = int(plot.value * LTV)
        return {
            "buy": plot.value,
            "sell_back": int(plot.value * 0.85),
            "rent_per_day": plot.rent_per_day,
            "mortgage": {
                "max_principal": principal,
                "apr": 0.095,
                "payment_per_day": max(1, int(principal * 0.095 / 365)),
            },
        }

    def _holding_json(self, plot: Plot) -> dict[str, Any]:
        return {
            "plot_id": plot.plot_id,
            "status": plot.status,
            "value": plot.value,
            "kind": plot.kind,
            "category": plot.category,
        }

    def _mortgage_json(self, mortgage: Mortgage) -> dict[str, Any]:
        return {
            "mortgage_id": mortgage.mortgage_id,
            "plot_id": mortgage.plot_id,
            "principal": mortgage.principal,
            "balance": mortgage.balance,
            "apr": mortgage.apr,
            "payment_per_day": mortgage.payment_per_day,
            "missed_days": mortgage.missed_days,
            "status": mortgage.status,
        }

    def _biz_json(self, biz: Biz) -> dict[str, Any]:
        today = biz.series[-1] if biz.series else {"revenue": 0, "costs": 0}
        return {
            "business_id": biz.business_id,
            "plot_id": biz.plot_id,
            "category": biz.category,
            "name_parts": biz.name_parts,
            "price_level": biz.price_level,
            "hours": biz.hours,
            "staff": biz.staff,
            "quality": 0.5,
            "status": biz.status,
            "today": {
                "customers": 0,
                "revenue": today["revenue"],
                "costs": today["costs"],
                "profit": today["revenue"] - today["costs"],
            },
            "series_30d": [
                {"day": row["day"], "revenue": row["revenue"], "costs": row["costs"]}
                for row in biz.series[-30:]
            ],
            "profit_centi": biz.profit,
        }


def _q(query: dict[str, list[str]], name: str) -> str | None:
    values = query.get(name)
    if not values:
        return None
    return values[0]


def _cookie(headers: dict[str, str]) -> str | None:
    raw = headers.get("cookie") or ""
    for part in raw.split(";"):
        part = part.strip()
        if part.startswith("terra_session="):
            return part.split("=", 1)[1]
    return None


class Fixture:
    def __init__(self, scenario: Scenario, start: datetime) -> None:
        self.world = World(scenario, start)
        handler = _handler_factory(self.world)
        self._httpd = ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self._thread = threading.Thread(
            target=self._httpd.serve_forever, name="sim-fixture", daemon=True
        )
        self._thread.start()
        port = self._httpd.server_address[1]
        self.api_base = f"http://127.0.0.1:{port}/api/v1"
        self.mail_base = f"http://127.0.0.1:{port}/mailpit"
        self.world_base = f"http://127.0.0.1:{port}"
        self.metrics_url = f"http://127.0.0.1:{port}/metrics"

    def advance_to(self, moment: datetime) -> None:
        self.world.advance_to(moment)

    def export_account(self, account_id: str) -> dict[str, Any] | None:
        return self.world.export_account(account_id)

    def observation(self) -> dict[str, Any]:
        return self.world.observation()

    def close(self) -> None:
        self._httpd.shutdown()
        self._httpd.server_close()
        self._thread.join(timeout=5)


def _handler_factory(world: World) -> type[BaseHTTPRequestHandler]:
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def do_GET(self) -> None:  # noqa: N802
            self._dispatch()

        def do_POST(self) -> None:  # noqa: N802
            self._dispatch()

        def do_PATCH(self) -> None:  # noqa: N802
            self._dispatch()

        def do_DELETE(self) -> None:  # noqa: N802
            self._dispatch()

        def log_message(self, fmt: str, *args: Any) -> None:
            return

        def _dispatch(self) -> None:
            parsed = urlparse(self.path)
            length = int(self.headers.get("Content-Length", "0") or 0)
            raw = self.rfile.read(length) if length else b""
            body: dict[str, Any] = {}
            if raw:
                try:
                    loaded = json.loads(raw.decode("utf-8"))
                    if isinstance(loaded, dict):
                        body = loaded
                except json.JSONDecodeError:
                    body = {}
            headers = {key.lower(): value for key, value in self.headers.items()}
            status, payload, extra = world.handle(
                self.command, parsed.path, parse_qs(parsed.query), body, headers
            )
            if payload is None:
                data = b""
            elif isinstance(payload, str):
                data = payload.encode("utf-8")
            else:
                data = json.dumps(payload).encode("utf-8")
            self.send_response(status)
            if isinstance(payload, str):
                content_type = extra.get("content-type", "text/plain")
            elif payload is None:
                content_type = "text/plain"
            else:
                content_type = "application/json"
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            for key, value in extra.items():
                if key == "content-type":
                    continue
                self.send_header(key, value)
            self.end_headers()
            if self.command != "HEAD" and data:
                self.wfile.write(data)

    return Handler
