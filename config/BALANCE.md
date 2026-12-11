# Balance: a junior barista in Budapest

Snapshot is the HU block in `docs/reference/contracts/config.md`. Indexes are
1 at the start of that snapshot. Population is 1,686,000 (Budapest city
proper, the 2022 census rounded). Needs are full, so productivity is 1.
The building is one level, condition 1, no damage, no added floors.
`price_index` and `wage_index` are 1.

```
size_factor = ln(1 + 1686000/10000) = ln(169.6) = 5.133443
location    = 0.7 + 0.3 * 5.133443 / 5 = 1.008007
per_m2      = 45200 * 0.08 * 1.008007 = 3644.95 coins
```

The 0.08 in `plot_value_per_m2_expr` is the knob that puts this per-m²
figure here. Rent is `value * 0.055 / 365`.

## Hourly wage

Barista is ISCO major group 5. The snapshot wage is 12 coins/hour.
Junior multiplier is 0.8. Productivity at needs of 100 is

```
0.4 + 0.6 * (100*0.4 + 100*0.4 + 100*0.2) / 100 = 1
```

```
hourly wage = 12 * 0.8 * 1 * 1 = 9.60 coins
work day    = 9.60 * 8 hours (09:00–17:00) = 76.80 coins
week        = 76.80 * 5 = 384.00 coins
```

Net daily income spreads that week over seven days, because food and rent
are paid on Saturday and Sunday too:

```
384.00 / 7 = 54.86 coins/day
```

## Daily food

Food at home is the COICOP 01 share of consumption per person:

```
61.0 * 0.17 = 10.37 coins/day
```

Plus one standard café breakfast (`base_ticket` 6). A full restaurant
ticket (18) is a treat, not the everyday meal; it does not fit next to
rent on this wage.

```
daily food = 10.37 + 6.00 = 16.37 coins
```

## Rent for a 40 m² flat

Residential `kind_mult` is 1. One level, full condition:

```
value = 3644.95 * 40 = 145,798 coins
rent  = 145,798 * 0.055 / 365 = 21.97 coins/day
```

A 30-day month is 659.09 coins. A calendar month (365/12 days) is 668.24.
The standard rental unit in `housing.yaml` is 60 m², so a 60 m² unit is
1.5 times this: 32.96 coins/day. The acceptance case is the 40 m² flat.

## Income against living costs

```
living        = 16.37 + 21.97 = 38.34 coins/day
daily income  = 54.86
surplus       = 54.86 - 38.34 = 16.52
surplus / living = 16.52 / 38.34 = 43.1%
```

43% is inside the 20–60% band. The same ratio comes out of a 30-day month
(income 1,645.71, living 1,150.20).

## Starter grant

`starter_grant` is 1200 coins.

```
1200 / 38.34 = 31.3 days = 4.5 weeks
```

That is inside 3–5 weeks (21–35 days) of rent and food.

## A 1,000 m² commercial building

Commercial `kind_mult` is 1.4.

```
value = 3644.95 * 1000 * 1.4 = 5,102,930 coins
```

About 5,103 coins/m² of commercial floor, 1.4 times the residential 3,645.

## A 120 m² café

The café uses day hours `[8, 17)`, nine hours. The café `hour_profile`
over those hours sums to 7.5. Capacity is `120 * 0.14 = 16.8` customers
in an hour whose profile weight is 1.

Citywide café demand at profile weight 1, with `share = 0.08 * 0.20 = 0.016`:

```
1686000 * 61 * 0.016 / 16 / 6 = 17,141 customers/hour
```

One café's 16.8 is a sliver of that, so at standard price and full quality
it fills to capacity. Customers in the open hours:

```
16.8 * 7.5 = 126
revenue    = 126 * 6.00 = 756.00 coins
```

Costs, all per day:

```
stock      = 756.00 * 0.30 = 226.80
sales tax  = 756.00 * 0.08 = 60.48
margin     = 756.00 - 226.80 - 60.48 = 468.72
```

Sensible staff is 3, paid the regular major-group-5 wage (the
`shop_assistant` fallback is the same major group) for each open hour:

```
wages = 3 * 9 * 12 = 324.00
```

The premises are the 120 m² commercial building. An owner who trades there
forgoes the rent; a tenant pays it. Upkeep is on top, as in the design
note that costs are stock, wages, rent, upkeep and sales tax.

```
value  = 3644.95 * 120 * 1.4 = 612,351.60 coins
rent   = 612,352 * 0.055 / 365 = 92.27
upkeep = 612,352 * 0.01 / 365  = 16.78
```

**Standard** (3 staff, price 1.0, quality 1):

```
468.72 - 324.00 - 92.27 - 16.78 = +35.67 coins/day
```

Quality at 3 staff: hourly capacity 16.8, and the formula's full-staff
point is `capacity / 6 = 2.8`, so 3 staff saturates the staff term and
quality is `0.25 + 0.55 + 0.20 = 1`.

**Overpriced** (premium 1.3, still 3 staff). Attractiveness divides by
`price_mult` squared, so volume scales by `1/1.3^2` and revenue, after
the higher ticket, scales by `1/1.3`:

```
revenue = 756.00 / 1.3 = 581.54
margin  = 581.54 * 0.62 = 360.55
profit  = 360.55 - 324.00 - 92.27 - 16.78 = -72.50 coins/day
```

**Understaffed** (1 staff, standard price). One person covers a third of
the sensible crew. Quality falls to

```
0.25 + 0.55 * (1 / 2.8) + 0.20 = 0.646
```

and attractiveness is `0.646^1.5 ≈ 0.52` of the full café, which is still
more demand than one person can serve. The binding cap is the third:

```
revenue = 756.00 / 3 = 252.00
margin  = 252.00 * 0.62 = 156.24
wages   = 1 * 9 * 12 = 108.00
profit  = 156.24 - 108.00 - 92.27 - 16.78 = -60.81 coins/day
```

Property tax at the default 0.6% is another 10.07 coins/day on this
building. Standard profit stays positive (25.60). Both bad cases stay
negative.

So the café pays under standard staffing and a standard price, and loses
money when it is priced at premium or left with a single member of staff.
