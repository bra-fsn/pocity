"""Wall-clock budget implied by the tick acceleration and the API rate limit.

200 bots cannot each make two daily choices for 30 days at 2 mutations/s
inside a 24-minute accelerated window. Priority actions (buy, rent, bid,
business, civic, onboarding) are reserved first. Choice days are spread
across the run from whatever mutation slots remain.
"""

from __future__ import annotations

import hashlib
import random


def wall_seconds(days: int, acceleration: float) -> float:
    if acceleration <= 0:
        raise ValueError("acceleration must be positive")
    return days * 86_400 / acceleration


def mutation_capacity(days: int, acceleration: float, rate: float, burst: float) -> int:
    return int(burst + wall_seconds(days, acceleration) * rate)


def choice_budget(bots: int, days: int, acceleration: float, rate: float, burst: float) -> int:
    """Mutations left for daily choices after onboarding and a priority reserve.

    Onboarding is two mutations per bot (magic link and onboarding). The
    reserve is four further mutations per bot for housing, business and civic
    actions. Choices only spend what is left, so a 30-day 1800× run stays
    inside the rate-limit wall clock.
    """
    if bots <= 0:
        return 0
    capacity = mutation_capacity(days, acceleration, rate, burst)
    reserved = bots * 2 + bots * 4
    return max(0, capacity - reserved)


def choice_days_for(bot_index: int, seed: int, days: int, slots: int) -> set[int]:
    """Up to `slots` local day indexes, spread across the run. Stable for a seed."""
    if slots <= 0 or days <= 0:
        return set()
    if slots >= days:
        return set(range(days))
    digest = hashlib.sha256(f"{seed}:{bot_index}:choices".encode()).digest()
    rng = random.Random(int.from_bytes(digest[:8], "big"))
    step = days / slots
    picked: set[int] = set()
    for i in range(slots):
        base = int(i * step)
        span = max(1, int(step))
        picked.add(min(days - 1, base + rng.randrange(span)))
    return picked


def bot_seed(seed: int, index: int) -> int:
    digest = hashlib.sha256(f"{seed}:{index}".encode()).digest()
    return int.from_bytes(digest[:8], "big")
