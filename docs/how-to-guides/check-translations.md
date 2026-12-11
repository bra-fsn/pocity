# Check translations

UI text lives in `web/locales/<locale>.json` (en, hu, de, es, fr, pt, ja);
the terms are in `web/locales/GLOSSARY.md`. After touching any string, run
the extraction check. It needs only Node, not Docker, and exits non-zero on
hardcoded DOM text, keys used in code but missing from `en.json`, and keys
missing in another locale:

```bash
node tools/i18n-check.mjs
```

Reviewed exceptions go in `web/locales/allowlist.txt`. The language picker
is in the settings popover and the sign-in dialog. The rules for adding
strings are in the client section of
[CONVENTIONS.md](../plans/v1/CONVENTIONS.md#client-web); the full pass is
plan [24](../plans/v1/done/24-i18n.md).
