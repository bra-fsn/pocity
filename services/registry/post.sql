-- Build registry.cities, buildings and pois from osm2pgsql staging tables
-- and swap them in one transaction. Slope columns are filled afterwards.
-- Kind rules match registry_import/kind.py.

BEGIN;

SET LOCAL work_mem = '64MB';
SET LOCAL maintenance_work_mem = '256MB';
SET LOCAL lock_timeout = '120s';

CREATE INDEX IF NOT EXISTS _landuse_geom_gix ON registry._landuse USING GIST (geom);
CREATE INDEX IF NOT EXISTS _water_geom_gix ON registry._water USING GIST (geom);
CREATE INDEX IF NOT EXISTS _place_geom_gix ON registry._place USING GIST (geom);
CREATE INDEX IF NOT EXISTS _place_name_idx ON registry._place (name);
CREATE INDEX IF NOT EXISTS _tz_geom_gix ON registry._tz USING GIST (geom);

ANALYZE registry._b;
ANALYZE registry._p;
ANALYZE registry._admin;
ANALYZE registry._landuse;
ANALYZE registry._water;
ANALYZE registry._place;
ANALYZE registry._tz;

CREATE TEMP TABLE admin_poly AS
SELECT
    a.osm_id,
    a.admin_level,
    NULLIF(btrim(a.name), '') AS name,
    COALESCE(a.names, '{}'::jsonb) AS names,
    a.population,
    CASE
        WHEN a.iso3166_1 ~ '^[A-Za-z]{2}$' THEN upper(a.iso3166_1)
        ELSE NULL
    END AS iso3166_1,
    g.mpg
FROM registry._admin AS a
CROSS JOIN LATERAL (
    SELECT ST_Multi(
        ST_CollectionExtract(ST_MakeValid(a.geom), 3)
    )::geometry(MultiPolygon, 4326) AS mpg
) AS g
WHERE upper(a.osm_type) = 'R'
  AND g.mpg IS NOT NULL
  AND NOT ST_IsEmpty(g.mpg);

CREATE INDEX admin_poly_geom_gix ON admin_poly USING GIST (mpg);
ANALYZE admin_poly;

-- Level 8 municipalities, plus a level 6/7 whose children are level 9
-- districts and that contains no level 8 (Budapest), plus level 7 where
-- the containing country has no level 8 at all.
CREATE TEMP TABLE city_ids AS
WITH country AS (
    SELECT osm_id, mpg
    FROM admin_poly
    WHERE admin_level = 2
),
country_with_8 AS (
    SELECT c.osm_id
    FROM country AS c
    WHERE EXISTS (
        SELECT 1
        FROM admin_poly AS child
        WHERE child.admin_level = 8
          AND ST_Contains(c.mpg, ST_PointOnSurface(child.mpg))
    )
),
chosen AS (
    SELECT osm_id
    FROM admin_poly
    WHERE admin_level = 8
      AND name IS NOT NULL
    UNION
    SELECT p.osm_id
    FROM admin_poly AS p
    WHERE p.admin_level IN (6, 7)
      AND p.name IS NOT NULL
      AND EXISTS (
          SELECT 1
          FROM admin_poly AS district
          WHERE district.admin_level = 9
            AND ST_Contains(p.mpg, ST_PointOnSurface(district.mpg))
      )
      AND NOT EXISTS (
          SELECT 1
          FROM admin_poly AS municipality
          WHERE municipality.admin_level = 8
            AND ST_Contains(p.mpg, ST_PointOnSurface(municipality.mpg))
      )
    UNION
    SELECT p.osm_id
    FROM admin_poly AS p
    JOIN country AS c ON ST_Contains(c.mpg, ST_PointOnSurface(p.mpg))
    WHERE p.admin_level = 7
      AND p.name IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM country_with_8 AS hit WHERE hit.osm_id = c.osm_id)
    UNION
    SELECT p.osm_id
    FROM admin_poly AS p
    WHERE p.admin_level = 7
      AND p.name IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM admin_poly AS municipality WHERE municipality.admin_level = 8)
      AND NOT EXISTS (
          SELECT 1
          FROM country AS c
          WHERE ST_Contains(c.mpg, ST_PointOnSurface(p.mpg))
      )
)
SELECT DISTINCT osm_id FROM chosen;

CREATE FUNCTION pg_temp.building_civic(tag text) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE tag
        WHEN 'school' THEN 'school'
        WHEN 'university' THEN 'university'
        WHEN 'college' THEN 'college'
        WHEN 'kindergarten' THEN 'kindergarten'
        WHEN 'hospital' THEN 'hospital'
        WHEN 'clinic' THEN 'clinic'
        WHEN 'church' THEN 'place_of_worship'
        WHEN 'chapel' THEN 'place_of_worship'
        WHEN 'cathedral' THEN 'place_of_worship'
        WHEN 'mosque' THEN 'place_of_worship'
        WHEN 'synagogue' THEN 'place_of_worship'
        WHEN 'temple' THEN 'place_of_worship'
        WHEN 'shrine' THEN 'place_of_worship'
        WHEN 'religious' THEN 'place_of_worship'
        WHEN 'library' THEN 'library'
        WHEN 'museum' THEN 'museum'
        WHEN 'police' THEN 'police'
        WHEN 'fire_station' THEN 'fire_station'
        WHEN 'townhall' THEN 'townhall'
        WHEN 'government' THEN 'townhall'
        WHEN 'civic' THEN 'townhall'
        WHEN 'public' THEN 'townhall'
        WHEN 'bank' THEN 'bank'
        WHEN 'post_office' THEN 'post_office'
        ELSE NULL
    END
$$;

CREATE TABLE registry.cities_new (
    city_id bigint PRIMARY KEY,
    name text NOT NULL,
    names jsonb NOT NULL DEFAULT '{}',
    admin_level smallint NOT NULL,
    country char(2) NOT NULL,
    tz text NOT NULL,
    population integer,
    geom geometry(MultiPolygon, 4326) NOT NULL,
    center geometry(Point, 4326) NOT NULL
);

INSERT INTO registry.cities_new (
    city_id, name, names, admin_level, country, tz, population, geom, center
)
SELECT
    p.osm_id,
    p.name,
    p.names,
    p.admin_level,
    COALESCE(
        (
            SELECT c.iso3166_1
            FROM admin_poly AS c
            WHERE c.admin_level = 2
              AND c.iso3166_1 IS NOT NULL
              AND ST_Covers(c.mpg, ST_PointOnSurface(p.mpg))
            ORDER BY ST_Area(c.mpg::geography), c.osm_id
            LIMIT 1
        ),
        'XX'
    )::char(2),
    'UTC',
    p.population,
    p.mpg,
    COALESCE(
        (
            SELECT pl.geom
            FROM registry._place AS pl
            WHERE pl.place IN ('city', 'town', 'village')
              AND pl.name = p.name
              AND ST_Covers(p.mpg, pl.geom)
            ORDER BY CASE pl.place
                WHEN 'city' THEN 0
                WHEN 'town' THEN 1
                ELSE 2
            END, pl.osm_id
            LIMIT 1
        ),
        ST_PointOnSurface(p.mpg)
    )
FROM admin_poly AS p
JOIN city_ids AS ids ON ids.osm_id = p.osm_id;

CREATE INDEX cities_new_geom_idx ON registry.cities_new USING GIST (geom);
ANALYZE registry.cities_new;

UPDATE registry.cities_new AS c
SET tz = picked.tzid
FROM (
    SELECT
        city.city_id,
        COALESCE(
            (
                SELECT t.tzid
                FROM registry._tz AS t
                WHERE t.tzid IS NOT NULL
                  AND ST_Covers(t.geom, ST_PointOnSurface(city.geom))
                ORDER BY ST_Area(t.geom::geography), t.tzid
                LIMIT 1
            ),
            (
                SELECT t.tzid
                FROM registry._tz AS t
                WHERE t.tzid IS NOT NULL
                ORDER BY t.geom <-> ST_PointOnSurface(city.geom)
                LIMIT 1
            ),
            'UTC'
        ) AS tzid
    FROM registry.cities_new AS city
) AS picked
WHERE c.city_id = picked.city_id;

CREATE TABLE registry.buildings_new (
    plot_id text PRIMARY KEY,
    geom geometry(MultiPolygon, 4326) NOT NULL,
    centroid geometry(Point, 4326) NOT NULL,
    area_m2 real NOT NULL,
    height_m real,
    levels smallint,
    building_tag text,
    kind text NOT NULL,
    category text,
    civic_kind text,
    city_id bigint,
    landuse text,
    address text,
    base_m real,
    slope_deg real,
    buildable boolean,
    osm_version integer NOT NULL,
    in_water boolean NOT NULL DEFAULT false,
    CONSTRAINT buildings_new_kind_chk CHECK (
        kind IN ('residential', 'commercial', 'mixed', 'civic', 'industrial', 'other')
    ),
    CONSTRAINT buildings_new_plot_chk CHECK (plot_id ~ '^[wr][0-9]+$')
);

INSERT INTO registry.buildings_new (
    plot_id, geom, centroid, area_m2, height_m, levels, building_tag,
    kind, category, civic_kind, city_id, landuse, address,
    base_m, slope_deg, buildable, osm_version, in_water
)
SELECT
    CASE upper(b.osm_type)
        WHEN 'W' THEN 'w'
        WHEN 'R' THEN 'r'
    END || b.osm_id::text,
    g.geom,
    ST_PointOnSurface(g.geom),
    ST_Area(g.geom::geography)::real,
    b.height_m,
    b.levels,
    NULLIF(btrim(b.building), ''),
    'other',
    NULL,
    NULL,
    NULL,
    NULL,
    CASE
        WHEN NULLIF(btrim(b.addr_street), '') IS NOT NULL
         AND NULLIF(btrim(b.addr_housenumber), '') IS NOT NULL
        THEN btrim(b.addr_street) || ' ' || btrim(b.addr_housenumber)
    END,
    NULL,
    NULL,
    NULL,
    COALESCE(b.osm_version, 0),
    false
FROM registry._b AS b
CROSS JOIN LATERAL (
    SELECT ST_Multi(
        ST_CollectionExtract(ST_MakeValid(b.geom), 3)
    )::geometry(MultiPolygon, 4326) AS geom
) AS g
WHERE upper(b.osm_type) IN ('W', 'R')
  AND g.geom IS NOT NULL
  AND NOT ST_IsEmpty(g.geom)
  AND ST_Area(g.geom::geography) > 0;

CREATE INDEX buildings_new_geom_idx ON registry.buildings_new USING GIST (geom);
CREATE INDEX buildings_new_centroid_idx ON registry.buildings_new USING GIST (centroid);
CREATE INDEX buildings_new_geog_idx ON registry.buildings_new USING GIST ((geom::geography));
ANALYZE registry.buildings_new;

UPDATE registry.buildings_new AS b
SET landuse = picked.landuse
FROM (
    SELECT DISTINCT ON (b2.plot_id)
        b2.plot_id,
        l.landuse
    FROM registry.buildings_new AS b2
    JOIN registry._landuse AS l ON ST_Covers(l.geom, b2.centroid)
    ORDER BY b2.plot_id, ST_Area(l.geom::geography), l.landuse
) AS picked
WHERE b.plot_id = picked.plot_id;

-- Area on geography once per city, not once per building and candidate city.
CREATE TEMP TABLE city_area AS
SELECT city_id, ST_Area(geom::geography) AS area
FROM registry.cities_new;

UPDATE registry.buildings_new AS b
SET city_id = picked.city_id
FROM (
    SELECT DISTINCT ON (b2.plot_id)
        b2.plot_id,
        c.city_id
    FROM registry.buildings_new AS b2
    JOIN registry.cities_new AS c ON ST_Covers(c.geom, b2.centroid)
    JOIN city_area AS ca ON ca.city_id = c.city_id
    ORDER BY b2.plot_id, ca.area, c.city_id
) AS picked
WHERE b.plot_id = picked.plot_id;

UPDATE registry.buildings_new AS b
SET in_water = true
WHERE EXISTS (
    SELECT 1
    FROM registry._water AS w
    WHERE ST_Covers(w.geom, b.centroid)
);

CREATE INDEX buildings_new_city_idx ON registry.buildings_new (city_id);

CREATE TEMP TABLE poi_scored AS
SELECT
    upper(p.osm_type) AS osm_type,
    p.osm_id,
    p.geom,
    p.name,
    COALESCE(p.names, '{}'::jsonb) AS names,
    p.osm_version,
    e.key AS osm_key,
    btrim(v.val) AS osm_value,
    cat.category,
    civ.civic_kind,
    CASE e.key
        WHEN 'amenity' THEN 1
        WHEN 'shop' THEN 2
        WHEN 'tourism' THEN 3
        WHEN 'leisure' THEN 4
        WHEN 'office' THEN 5
        WHEN 'craft' THEN 6
        WHEN 'healthcare' THEN 7
        ELSE 8
    END AS key_prio
FROM registry._p AS p
CROSS JOIN LATERAL jsonb_each_text(p.tags) AS e(key, value)
CROSS JOIN LATERAL regexp_split_to_table(e.value, '\s*;\s*') AS v(val)
LEFT JOIN registry._cat_map AS cat
    ON cat.osm_key = e.key AND cat.osm_value = btrim(v.val)
LEFT JOIN registry._civic_map AS civ
    ON civ.osm_key = e.key AND civ.osm_value = btrim(v.val)
WHERE btrim(v.val) <> ''
  AND p.geom IS NOT NULL;

CREATE TEMP TABLE poi_best_cat AS
SELECT DISTINCT ON (osm_type, osm_id)
    osm_type, osm_id, osm_key, osm_value, category
FROM poi_scored
WHERE category IS NOT NULL
ORDER BY osm_type, osm_id,
    CASE category
        WHEN 'hotel' THEN 1
        WHEN 'groceries' THEN 2
        WHEN 'restaurant' THEN 3
        WHEN 'cafe' THEN 4
        WHEN 'bar' THEN 5
        ELSE 6
    END,
    category,
    key_prio,
    osm_key;

CREATE TEMP TABLE poi_best_civic AS
SELECT DISTINCT ON (osm_type, osm_id)
    osm_type, osm_id, osm_key, osm_value, civic_kind
FROM poi_scored
WHERE civic_kind IS NOT NULL
ORDER BY osm_type, osm_id,
    CASE civic_kind
        WHEN 'hospital' THEN 1
        WHEN 'university' THEN 2
        WHEN 'school' THEN 3
        WHEN 'college' THEN 4
        WHEN 'kindergarten' THEN 5
        WHEN 'townhall' THEN 6
        WHEN 'police' THEN 7
        WHEN 'fire_station' THEN 8
        WHEN 'library' THEN 9
        WHEN 'museum' THEN 10
        WHEN 'place_of_worship' THEN 11
        WHEN 'clinic' THEN 12
        WHEN 'bank' THEN 13
        WHEN 'post_office' THEN 14
        ELSE 100
    END,
    civic_kind,
    key_prio;

CREATE TEMP TABLE poi_fallback AS
SELECT DISTINCT ON (osm_type, osm_id)
    osm_type, osm_id, osm_key, osm_value, geom, name, names, osm_version
FROM poi_scored
ORDER BY osm_type, osm_id, key_prio, osm_key, osm_value;

CREATE TABLE registry.pois_new (
    poi_id text PRIMARY KEY,
    plot_id text,
    geom geometry(Point, 4326) NOT NULL,
    name text,
    names jsonb NOT NULL DEFAULT '{}',
    osm_key text NOT NULL,
    osm_value text NOT NULL,
    category text,
    civic_kind text,
    CONSTRAINT pois_new_id_chk CHECK (poi_id ~ '^[nwr][0-9]+$')
);

INSERT INTO registry.pois_new (
    poi_id, plot_id, geom, name, names, osm_key, osm_value, category, civic_kind
)
SELECT
    CASE fb.osm_type
        WHEN 'N' THEN 'n'
        WHEN 'W' THEN 'w'
        WHEN 'R' THEN 'r'
    END || fb.osm_id::text,
    NULL,
    ST_SetSRID(ST_MakePoint(ST_X(fb.geom), ST_Y(fb.geom)), 4326),
    fb.name,
    fb.names,
    COALESCE(cat.osm_key, civ.osm_key, fb.osm_key),
    COALESCE(cat.osm_value, civ.osm_value, fb.osm_value),
    cat.category,
    civ.civic_kind
FROM poi_fallback AS fb
LEFT JOIN poi_best_cat AS cat USING (osm_type, osm_id)
LEFT JOIN poi_best_civic AS civ USING (osm_type, osm_id)
WHERE fb.osm_type IN ('N', 'W', 'R');

CREATE INDEX pois_new_geom_idx ON registry.pois_new USING GIST (geom);
ANALYZE registry.pois_new;

-- Point in building: smallest footprint wins.
UPDATE registry.pois_new AS p
SET plot_id = (
    SELECT b.plot_id
    FROM registry.buildings_new AS b
    WHERE ST_Covers(b.geom, p.geom)
    ORDER BY b.area_m2, b.plot_id
    LIMIT 1
);

-- Otherwise the nearest building within 8 m, on geography.
UPDATE registry.pois_new AS p
SET plot_id = (
    SELECT b.plot_id
    FROM registry.buildings_new AS b
    WHERE ST_DWithin(p.geom::geography, b.geom::geography, 8)
    ORDER BY p.geom::geography <-> b.geom::geography, b.plot_id
    LIMIT 1
)
WHERE p.plot_id IS NULL;

CREATE INDEX pois_new_plot_idx ON registry.pois_new (plot_id);

CREATE TEMP TABLE plot_category AS
SELECT DISTINCT ON (plot_id)
    plot_id,
    category
FROM registry.pois_new
WHERE plot_id IS NOT NULL
  AND category IS NOT NULL
ORDER BY plot_id,
    CASE category
        WHEN 'hotel' THEN 1
        WHEN 'groceries' THEN 2
        WHEN 'restaurant' THEN 3
        WHEN 'cafe' THEN 4
        WHEN 'bar' THEN 5
        ELSE 6
    END,
    category;

CREATE TEMP TABLE plot_civic AS
SELECT DISTINCT ON (plot_id)
    plot_id,
    civic_kind
FROM registry.pois_new
WHERE plot_id IS NOT NULL
  AND civic_kind IS NOT NULL
ORDER BY plot_id,
    CASE civic_kind
        WHEN 'hospital' THEN 1
        WHEN 'university' THEN 2
        WHEN 'school' THEN 3
        WHEN 'college' THEN 4
        WHEN 'kindergarten' THEN 5
        WHEN 'townhall' THEN 6
        WHEN 'police' THEN 7
        WHEN 'fire_station' THEN 8
        WHEN 'library' THEN 9
        WHEN 'museum' THEN 10
        WHEN 'place_of_worship' THEN 11
        WHEN 'clinic' THEN 12
        WHEN 'bank' THEN 13
        WHEN 'post_office' THEN 14
        ELSE 100
    END,
    civic_kind;

UPDATE registry.buildings_new AS b
SET
    category = pc.category,
    civic_kind = COALESCE(pv.civic_kind, pg_temp.building_civic(b.building_tag)),
    kind = CASE
        WHEN COALESCE(pv.civic_kind, pg_temp.building_civic(b.building_tag)) IS NOT NULL
            THEN 'civic'
        -- Commercial no longer needs a business POI: a commercial plot with no
        -- business is an "office" (onboarding's workplace for desk jobs, see
        -- config/professions.yaml). Residential-tagged buildings stay mixed
        -- or residential.
        WHEN (
            b.building_tag IN ('commercial', 'retail', 'supermarket', 'kiosk', 'office')
            OR b.landuse IN ('commercial', 'retail')
        ) AND (
            pc.category IS NOT NULL
            OR b.building_tag IS NULL
            OR b.building_tag NOT IN ('apartments', 'house', 'residential', 'detached', 'terrace')
        ) THEN 'commercial'
        WHEN pc.category IS NOT NULL AND (
            b.building_tag IN ('apartments', 'house', 'residential', 'detached', 'terrace')
            OR b.landuse = 'residential'
        ) THEN 'mixed'
        WHEN b.building_tag IN ('apartments', 'house', 'residential', 'detached', 'terrace')
            OR b.landuse = 'residential'
            THEN 'residential'
        WHEN b.building_tag = 'industrial' OR b.landuse = 'industrial'
            THEN 'industrial'
        ELSE 'other'
    END
FROM registry.buildings_new AS src
LEFT JOIN plot_category AS pc ON pc.plot_id = src.plot_id
LEFT JOIN plot_civic AS pv ON pv.plot_id = src.plot_id
WHERE b.plot_id = src.plot_id;

DROP INDEX registry.buildings_new_geog_idx;

DROP TABLE IF EXISTS registry.cities;
DROP TABLE IF EXISTS registry.buildings;
DROP TABLE IF EXISTS registry.pois;

ALTER TABLE registry.cities_new RENAME TO cities;
ALTER TABLE registry.buildings_new RENAME TO buildings;
ALTER TABLE registry.pois_new RENAME TO pois;

ALTER INDEX registry.cities_new_geom_idx RENAME TO cities_geom_idx;
ALTER INDEX registry.buildings_new_geom_idx RENAME TO buildings_geom_idx;
ALTER INDEX registry.buildings_new_centroid_idx RENAME TO buildings_centroid_idx;
ALTER INDEX registry.buildings_new_city_idx RENAME TO buildings_city_idx;
ALTER INDEX registry.pois_new_geom_idx RENAME TO pois_geom_idx;
ALTER INDEX registry.pois_new_plot_idx RENAME TO pois_plot_idx;

ALTER TABLE registry.cities RENAME CONSTRAINT cities_new_pkey TO cities_pkey;
ALTER TABLE registry.buildings RENAME CONSTRAINT buildings_new_pkey TO buildings_pkey;
ALTER TABLE registry.buildings RENAME CONSTRAINT buildings_new_kind_chk TO buildings_kind_chk;
ALTER TABLE registry.buildings RENAME CONSTRAINT buildings_new_plot_chk TO buildings_plot_chk;
ALTER TABLE registry.pois RENAME CONSTRAINT pois_new_pkey TO pois_pkey;
ALTER TABLE registry.pois RENAME CONSTRAINT pois_new_id_chk TO pois_id_chk;

CREATE TABLE IF NOT EXISTS registry.import_meta (
    key text PRIMARY KEY,
    value text
);

INSERT INTO registry.import_meta (key, value)
SELECT
    'bbox',
    COALESCE(
        (
            SELECT
                trim(to_char(ST_XMin(ext), 'FM999990.000000')) || ',' ||
                trim(to_char(ST_YMin(ext), 'FM999990.000000')) || ',' ||
                trim(to_char(ST_XMax(ext), 'FM999990.000000')) || ',' ||
                trim(to_char(ST_YMax(ext), 'FM999990.000000'))
            FROM (
                SELECT ST_Extent(geom)::box2d AS ext
                FROM registry.buildings
            ) AS extent
            WHERE ext IS NOT NULL
        ),
        ''
    )
ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value;

COMMIT;
