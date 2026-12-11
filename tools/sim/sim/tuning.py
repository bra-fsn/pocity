"""Rule table that maps a failed check to config keys. No model calls."""

from __future__ import annotations

from sim.checks import Check

# (key, direction when the failure is the usual one, why)
# supply_drift flips the direction when the supply is shrinking.
_RULES: dict[str, list[tuple[str, str, str]]] = {
    "supply_drift": [
        (
            "professions.seniority.junior.mult",
            "decrease",
            "starter wages are minted every day",
        ),
        (
            "economy.rent_yield_per_year",
            "increase",
            "rent paid to NPC landlords is burned",
        ),
        (
            "economy.upkeep_per_year_of_value",
            "increase",
            "upkeep on owned plots is burned",
        ),
        (
            "businesses.categories.*.base_ticket",
            "decrease",
            "NPC customers at a player business mint coins",
        ),
    ],
    "renter_net": [
        (
            "economy.rent_yield_per_year",
            "decrease",
            "daily rent is the main drain on a renter",
        ),
        (
            "professions.seniority.junior.mult",
            "increase",
            "a junior wage has to clear rent and still save",
        ),
        (
            "housing.homeless.productivity_mult",
            "increase",
            "only if renters are being pushed back to homeless and earning less",
        ),
    ],
    "shopkeeper_profit": [
        (
            "businesses.npc_filler.slack",
            "decrease",
            "a smaller NPC filler leaves more customers for player shops",
        ),
        (
            "businesses.npc_filler.npc_quality",
            "decrease",
            "weaker NPC shops lose customers to players",
        ),
        (
            "businesses.categories.*.base_ticket",
            "increase",
            "a higher ticket lifts revenue if costs are the problem",
        ),
        (
            "economy.default_taxes.sales_rate",
            "decrease",
            "sales tax comes out of the business before profit",
        ),
    ],
    "archetype_wealth": [
        (
            "economy.rent_yield_per_year",
            "decrease",
            "if landlords lead, rent is too rich; if renters trail, rent is too high",
        ),
        (
            "bank.mortgage.ltv",
            "decrease",
            "if owners lead, cheaper leverage slows the land grab",
        ),
        (
            "economy.bankruptcy.fire_sale_ratio",
            "increase",
            "if flippers lead, fire sales are too cheap",
        ),
        (
            "economy.transfer_tax",
            "increase",
            "a higher transfer tax taxes repeated buying",
        ),
    ],
    "bankruptcy_resolution": [
        (
            "economy.auction.fire_sale_days",
            "decrease",
            "an empty fire sale should reach demolition sooner",
        ),
        (
            "economy.bankruptcy.reset_after_days",
            "decrease",
            "the bankrupt holding should return to the pool inside the run",
        ),
        (
            "economy.bankruptcy.grace_days",
            "decrease",
            "only if holdings sit in arrears and never open an auction",
        ),
    ],
    "npc_share_drop": [
        (
            "businesses.npc_filler.slack",
            "increase",
            "the filler should not vanish the day players open a shop",
        ),
        (
            "economy.plot_value_per_m2_expr",
            "increase",
            "dearer plots slow the rush of new player businesses",
        ),
        (
            "bank.mortgage.ltv",
            "decrease",
            "less leverage means fewer shops open on the same day",
        ),
    ],
}


def suggestions(checks: list[Check]) -> list[str]:
    lines: list[str] = []
    for check in checks:
        if check.status == "PASS":
            continue
        if check.status == "WARN" and _is_horizon(check):
            lines.append(
                f"{check.id}: WARN is the run length, not the balance. "
                "Extend the scenario before changing config."
            )
            continue
        rules = _RULES.get(check.id, [])
        if not rules:
            lines.append(f"{check.id}: {check.status} {check.detail}")
            continue
        lines.append(f"{check.id} {check.status} ({check.detail}):")
        for key, direction, why in rules:
            shown = direction
            if check.id == "supply_drift" and check.direction == "deflate":
                shown = "increase" if direction == "decrease" else "decrease"
            lines.append(f"- `{key}`: {shown}. {why}.")
    return lines


def _is_horizon(check: Check) -> bool:
    text = check.detail.lower()
    return "before day" in text or "need 15" in text or "fewer than 2" in text
