# 29 — Business capacity follows the building, with a cap

**Depends on:** 09, 16.
**Owns:** `crates/core/src/economy/business.rs`, `config/businesses.yaml`,
`config/BALANCE.md`, the matching tick and sim tests.

## Problem

NPC capacity is linear in the **plot polygon area**, with no cap. The
live tick test had a café on an 8,377 m² polygon selling about 7,040
coins an hour, against about 100 for the 120 m² café in BALANCE.md.
Large plots (malls, campuses, parks with a kiosk) would dominate the
economy.

## Spec

1. Capacity uses the **building's usable floor area**: footprint ×
   levels (`building:levels`, default by building type), times a
   per-category share of the floor that is sales space.
2. A **per-category cap** in `businesses.yaml` (for example a café at
   most 250 m² of sales floor), with a soft knee rather than a hard
   wall, so bigger places still earn a little more.
3. The same function serves the staff cap (plan 28, item 6).
4. Update BALANCE.md with the new numbers and re-run
   `configctl simulate config --city budapest --days 30`.

## Acceptance

- The live tick test's café earns within 2× of BALANCE.md's café.
- Property test: capacity is monotonic in floor area and never exceeds
  the cap times the knee factor.
