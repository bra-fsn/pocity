# 08 — Weather bake writes to S3

**Wave:** 1.
**Depends on:** T01 (Floci and the edge `/world/` route).
**Owns:** `services/weather/**`, `web/js/weather/weather.js`.

## Goal

The existing GFS weather bake (`services/weather/bake.py`, see
[docs/explanation/weather.md](../../../explanation/weather.md)) writes to a local directory served at
`/wx/`. Make it write to object storage instead, at
`terra-world/wx/...` served at `/world/wx/...` (see
[contracts/storage.md](../../../reference/contracts/storage.md)). Keep the frame format
byte-for-byte identical.

## Spec

1. **Output backend:** `bake.py` gets an output abstraction with two
   implementations, chosen by env:
   - `WX_OUTPUT=s3` (default in compose): boto3 against the
     `S3_*` variables.
     - Upload each frame PNG with `Cache-Control: public, max-age=31536000, immutable`
       and `Content-Type: image/png`.
     - Upload `wx/latest.json` **last**, with `max-age=300`.
   - `WX_OUTPUT=dir` keeps the current local-directory behaviour, for
     offline debugging.
2. **Retention:** after a successful upload, delete the prefixes of
   cycles older than the newest two (`list_objects_v2` on `wx/` with a
   delimiter).
3. **Atomicity:** the manifest only references frames that have already
   been uploaded. If any upload fails, the manifest is not updated.
4. **Client:** in `web/js/weather/weather.js`, change the base path from
   `/wx/` to `/world/wx/`. That is the only client change. Keep the
   existing `?wx=` override working.
5. **Docs:** update `docs/explanation/weather.md`, in the serving section and the
   paths, to say the frames live in object storage behind the edge.

## Acceptance

- `docker compose --profile data run --rm weather python bake.py --once --steps 3`
  uploads frames and the manifest, which Floci lists under
  `terra-world/wx/`.
- `curl -I localhost:8091/world/wx/latest.json` returns `200` with
  `Cache-Control: max-age=300`, and a frame URL returns `immutable`.
- The browser shows real weather again: the HUD weather pill, rain and
  snow, and the zoomed-out overlay, with no console errors.
- A second `--once` run with the same cycle uploads nothing new.

## Review amendments (binding; they override anything above)

- In loop mode, also subscribe to `admin.weather.run`, and run one bake immediately when it arrives.
