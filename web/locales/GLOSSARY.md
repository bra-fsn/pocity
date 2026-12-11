# Glossary

Launch locales: English (`en`), Hungarian (`hu`), German (`de`), Spanish (`es`), French (`fr`), Portuguese (`pt`, Brazilian usage), Japanese (`ja`).

The product name **Pocket City** stays in Latin in every locale. Street, place and POI names come from the map tiles, not from these files.

Coins are integer centi-coins in the API. `formatCoins` in `web/js/i18n.js` shows whole coins, rounded down, with grouping for the active locale. These parameter names are centi-coins when they are numbers, and `t()` formats them: `needed`, `amount`, `top_bid`, `price`, `repair_cost`, `fire_sale_price`, `rent_per_day`, `wage_per_hour`, `to_escrow`, `cost`, `balance`, `down_payment`, `payment`, `value`, `ask`.

`grace_until`, `until`, `effective_from`, `closes_at`, `opens_at` and `created_at` are formatted as local date and time when they are ISO timestamps, epoch millis, or `Date` values.

Hungarian and Japanese messages that count something use a single ICU `other` branch. After a numeral, Hungarian stays in the singular (`2 telek`, not `2 telkek`). French follows the usual rule that 0 and 1 share the `one` form (`0 parcelle`, `2 parcelles`).

| Term | en | hu | de | es | fr | pt | ja |
|---|---|---|---|---|---|---|---|
| coin | coin | érme | Münze | moneda | pièce | moeda | コイン |
| plot | plot | telek | Grundstück | parcela | parcelle | lote | 区画 |
| landmark | landmark | nevezetesség | Wahrzeichen | hito | lieu emblématique | marco | ランドマーク |
| council | council | tanács | Rat | concejo | conseil | conselho | 議会 |
| business | business | üzlet | Geschäft | negocio | commerce | negócio | 店 |
| avatar | avatar | avatár | Avatar | avatar | avatar | avatar | アバター |
| diary | diary | napló | Tagebuch | diario | journal | diário | 日記 |
| rent | rent | bérlet | Miete | alquiler | loyer | aluguel | 家賃 |
| wallet | wallet | pénztárca | Börse | monedero | bourse | carteira | 財布 |
| bid | bid | ajánlat | Gebot | puja | enchère | lance | 入札 |
| auction | auction | árverés | Auktion | subasta | enchère | leilão | 競売 |
| tax | tax | adó | Steuer | impuesto | impôt | imposto | 税 |
| wage | wage | bér | Lohn | salario | salaire | salário | 賃金 |
| homeless | homeless | hajléktalan | obdachlos | sin hogar | sans abri | sem teto | 住まいなし |
| mayor | mayor | polgármester | Bürgermeister | alcalde | maire | prefeito | 市長 |

Voice: informal (`du`, `tú`, `tu`, `você`). Japanese UI is polite; diary lines are plain past, the way a notebook reads.

## Keys

Catalogues are flat. A key is `area.rest`.

| Prefix | What it is |
|---|---|
| `plot.` `cat.` `job.` `wx.` `status.` `hud.` `tool.` `map.` `settings.` | Current map and HUD |
| `onb.` | Sign-in and the four onboarding steps |
| `panel.` `choice.` `familiarity.` | Panels |
| `diary.` | Postcard lines. Several variants per fact, `diary.<fact>.<n>`, chosen by a hash of `(day, seq)` |
| `notify.` | One line per notification kind. `business_hint` uses `hint_key` as its own key |
| `err.` | Server error `key`, same suffix as the error code |
| `system.` | `bond.system_messages` entries |
| `biz.hint.` | Business hint keys from config |
| `prof.` `hobby.` `trait.` `mood.` `seniority.` `travel.` | Avatar words |
| `civic.` `lever.` `phase.` `budget.` | Council |
| `mail.magic.` | Magic-link subject and body. `{url}` is the sign-in link. The API copies these; it does not read this folder |
| `money.coins` `plot.count` | Plurals. `#` or `{formatted}` is the grouped number |

`registerMessages({ en, hu })` still fills keys the catalogue does not have. A locale file wins over a module dictionary.

An apostrophe is an apostrophe (`l'enchère`). To embed a brace, wrap it in quotes: `'{'`.

## Name builder

`config/names.yaml` is owned elsewhere. Adjective translations for German, Spanish, French and Portuguese are the dictionary form (masculine singular) because each id has one string and cannot agree with the noun. See the task report for the patch and the contract note.
