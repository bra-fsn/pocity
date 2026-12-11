-- Assertions for the synthetic extract in tests/fixture_osm.py.
-- Fails the session with an exception when a row is wrong.

DO $check$
DECLARE
    got integer;
    got_text text;
    got_real real;
    ratio real;
    leftover text;
BEGIN
    SELECT count(*) INTO got FROM registry.buildings;
    IF got <> 15 THEN
        RAISE EXCEPTION 'buildings = % (expected 15)', got;
    END IF;

    SELECT count(*) INTO got FROM registry.cities;
    IF got <> 3 THEN
        RAISE EXCEPTION 'cities = % (expected Budapest, Pilisvörösvár, Teststadt)', got;
    END IF;

    PERFORM 1 FROM registry.cities
    WHERE city_id = 1002 AND name = 'Budapest' AND admin_level = 6
      AND btrim(country) = 'HU' AND tz = 'Europe/Budapest' AND population = 1752000
      AND names->>'de' = 'Ofen'
      AND abs(ST_X(center) - 19.040) < 0.0001
      AND abs(ST_Y(center) - 47.500) < 0.0001;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Budapest city row is wrong: %',
            (SELECT row_to_json(c) FROM (
                SELECT city_id, name, admin_level, btrim(country) AS country, tz, population,
                       names, ST_AsText(center) AS center
                FROM registry.cities WHERE name = 'Budapest'
            ) c);
    END IF;

    PERFORM 1 FROM registry.cities
    WHERE city_id = 1005 AND name = 'Pilisvörösvár' AND admin_level = 8
      AND btrim(country) = 'HU' AND tz = 'Europe/Budapest' AND population = 14000;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Pilisvörösvár city row is wrong: %',
            (SELECT name || ' ' || admin_level || ' ' || tz FROM registry.cities WHERE city_id = 1005);
    END IF;

    PERFORM 1 FROM registry.cities
    WHERE city_id = 2002 AND name = 'Teststadt' AND admin_level = 7
      AND btrim(country) = 'AT' AND tz = 'Europe/Vienna';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Teststadt city row is wrong: %',
            (SELECT name || ' level ' || admin_level || ' ' || btrim(country) || ' ' || tz
             FROM registry.cities WHERE name = 'Teststadt');
    END IF;

    IF EXISTS (
        SELECT 1 FROM registry.cities
        WHERE name IN ('Hungary', 'Belváros', 'Pest', 'Testland')
    ) THEN
        RAISE EXCEPTION 'a non-city boundary was imported as a city';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w24435121' AND kind = 'civic' AND civic_kind = 'townhall'
      AND category IS NULL AND city_id = 1002
      AND height_m BETWEEN 95.5 AND 96.5
      AND address = 'Kossuth Lajos tér 1-3';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'parliament is wrong: %',
            (SELECT kind || ' ' || COALESCE(civic_kind, '') || ' ' || COALESCE(address, '') ||
                    ' h=' || COALESCE(height_m::text, '') || ' city=' || COALESCE(city_id::text, '')
             FROM registry.buildings WHERE plot_id = 'w24435121');
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3001' AND kind = 'commercial' AND category = 'cafe'
      AND landuse = 'commercial' AND city_id = 1002
      AND address = 'Váci utca 10' AND buildable IS TRUE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Váci utca cafe building is wrong: %',
            (SELECT kind || ' ' || COALESCE(category, '') || ' landuse=' || COALESCE(landuse, '') ||
                    ' addr=' || COALESCE(address, '') || ' buildable=' || COALESCE(buildable::text, '')
             FROM registry.buildings WHERE plot_id = 'w3001');
    END IF;

    PERFORM 1 FROM registry.pois
    WHERE poi_id = 'n500' AND plot_id = 'w3001' AND category = 'cafe'
      AND osm_key = 'amenity' AND osm_value = 'cafe' AND names->>'de' = 'Kaffee';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'cafe POI was not matched to w3001';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3002' AND kind = 'mixed' AND category = 'cafe' AND landuse = 'residential';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'house cafe should be mixed';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3003' AND kind = 'residential' AND levels = 5
      AND height_m BETWEEN 15.9 AND 16.1 AND category IS NULL;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'apartments height/levels are wrong';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3004' AND kind = 'industrial' AND landuse = 'industrial';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'industrial building is wrong';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3005' AND slope_deg > 0 AND base_m > 100
      AND (slope_deg <= 8 OR buildable IS FALSE);
    IF NOT FOUND THEN
        RAISE EXCEPTION 'hill slope/buildable is wrong: %',
            (SELECT slope_deg::text || ' base ' || base_m::text || ' buildable ' || buildable::text
             FROM registry.buildings WHERE plot_id = 'w3005');
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3006' AND buildable IS FALSE AND city_id = 1002;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'water building should be unbuildable';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3007' AND kind = 'other' AND category = 'groceries';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'shop in building=yes should be kind other, category groceries';
    END IF;

    SELECT ST_Distance(p.geom::geography, b.geom::geography) INTO got_real
    FROM registry.pois AS p
    JOIN registry.buildings AS b ON b.plot_id = 'w3008'
    WHERE p.poi_id = 'n503';
    IF got_real IS NULL OR got_real < 1 OR got_real > 8 THEN
        RAISE EXCEPTION 'restaurant POI distance is % m', got_real;
    END IF;

    PERFORM 1 FROM registry.pois WHERE poi_id = 'n503' AND plot_id = 'w3008' AND category = 'restaurant';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'restaurant POI was not matched within 8 m';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3008' AND kind = 'other' AND category = 'restaurant';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'building=yes with a restaurant should stay kind other';
    END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'w3009' AND city_id IS NULL AND kind = 'other';
    IF NOT FOUND THEN
        RAISE EXCEPTION 'building outside every city should have a null city_id';
    END IF;

    PERFORM 1 FROM registry.buildings WHERE plot_id = 'w3010' AND kind = 'commercial' AND category = 'bar';
    IF NOT FOUND THEN RAISE EXCEPTION 'bar building is wrong'; END IF;

    PERFORM 1 FROM registry.buildings WHERE plot_id = 'w3011' AND kind = 'other' AND category = 'hotel';
    IF NOT FOUND THEN RAISE EXCEPTION 'building=hotel should be kind other under the task kind list'; END IF;

    PERFORM 1 FROM registry.buildings WHERE plot_id = 'w3012' AND kind = 'commercial' AND category = 'pharmacy';
    IF NOT FOUND THEN RAISE EXCEPTION 'pharmacy building is wrong'; END IF;

    PERFORM 1 FROM registry.buildings WHERE plot_id = 'w3013' AND kind = 'commercial' AND category = 'groceries';
    IF NOT FOUND THEN RAISE EXCEPTION 'cafe+supermarket should pick groceries'; END IF;

    PERFORM 1 FROM registry.pois
    WHERE poi_id = 'n507' AND plot_id = 'w3013' AND osm_key = 'shop' AND osm_value = 'supermarket'
      AND category = 'groceries';
    IF NOT FOUND THEN RAISE EXCEPTION 'priority POI kept the wrong tag'; END IF;

    PERFORM 1 FROM registry.buildings
    WHERE plot_id = 'r4001' AND kind = 'civic' AND civic_kind = 'school' AND city_id = 1002;
    IF NOT FOUND THEN RAISE EXCEPTION 'school relation is wrong'; END IF;

    PERFORM 1 FROM registry.pois WHERE poi_id = 'r4001' AND plot_id = 'r4001' AND civic_kind = 'school';
    IF NOT FOUND THEN RAISE EXCEPTION 'school POI was not matched to its building'; END IF;

    PERFORM 1 FROM registry.pois WHERE poi_id = 'n508' AND plot_id IS NULL AND category = 'cafe';
    IF NOT FOUND THEN RAISE EXCEPTION 'lonely cafe should stay unmatched'; END IF;

    SELECT count(*) FILTER (WHERE p.plot_id IS NOT NULL)::real / count(*)::real INTO ratio
    FROM registry.pois AS p
    JOIN registry.cities AS c ON c.city_id = 1002 AND ST_Covers(c.geom, p.geom)
    WHERE p.category IS NOT NULL;
    IF ratio < 0.8 THEN
        RAISE EXCEPTION 'Budapest business POI match ratio is %', ratio;
    END IF;

    IF EXISTS (SELECT 1 FROM registry.buildings WHERE area_m2 <= 0 OR osm_version < 1) THEN
        RAISE EXCEPTION 'a building has no area or no osm version';
    END IF;

    IF EXISTS (SELECT 1 FROM registry.buildings WHERE buildable IS NULL OR slope_deg IS NULL OR base_m IS NULL) THEN
        RAISE EXCEPTION 'slope did not fill every building';
    END IF;

    SELECT value INTO got_text FROM registry.import_meta WHERE key = 'extract';
    IF got_text IS DISTINCT FROM 'fixture' THEN
        RAISE EXCEPTION 'import_meta.extract = %', got_text;
    END IF;

    SELECT value INTO got_text FROM registry.import_meta WHERE key = 'osm_timestamp';
    IF got_text IS DISTINCT FROM '2026-06-01T00:00:00Z' THEN
        RAISE EXCEPTION 'import_meta.osm_timestamp = %', got_text;
    END IF;

    SELECT value INTO got_text FROM registry.import_meta WHERE key = 'built_at';
    IF got_text IS NULL OR got_text !~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}T' THEN
        RAISE EXCEPTION 'import_meta.built_at = %', got_text;
    END IF;

    SELECT value INTO got_text FROM registry.import_meta WHERE key = 'bbox';
    IF got_text IS NULL OR got_text !~ '^-?[0-9]+(\.[0-9]+)?,-?[0-9]+(\.[0-9]+)?,-?[0-9]+(\.[0-9]+)?,-?[0-9]+(\.[0-9]+)?$' THEN
        RAISE EXCEPTION 'import_meta.bbox = %', got_text;
    END IF;

    SELECT value INTO got_text FROM registry.import_meta WHERE key = 'md5';
    IF got_text IS NULL OR got_text !~ '^[0-9a-f]{32}$' THEN
        RAISE EXCEPTION 'import_meta.md5 = %', got_text;
    END IF;

    SELECT count(*) INTO got
    FROM pg_tables
    WHERE schemaname = 'registry'
      AND tablename NOT IN ('cities', 'buildings', 'pois', 'import_meta');
    IF got <> 0 THEN
        SELECT string_agg(tablename, ',') INTO leftover
        FROM pg_tables
        WHERE schemaname = 'registry'
          AND tablename NOT IN ('cities', 'buildings', 'pois', 'import_meta');
        RAISE EXCEPTION 'staging tables left behind: %', leftover;
    END IF;

    IF EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_schema = 'registry' AND table_name = 'buildings' AND column_name = 'in_water'
    ) THEN
        RAISE EXCEPTION 'in_water column was not dropped';
    END IF;

    PERFORM 1 FROM pg_indexes
    WHERE schemaname = 'registry' AND indexname = 'cities_geom_idx' AND indexdef ILIKE '%gist%';
    IF NOT FOUND THEN RAISE EXCEPTION 'cities gist index missing'; END IF;

    PERFORM 1 FROM pg_indexes
    WHERE schemaname = 'registry' AND indexname = 'buildings_geom_idx' AND indexdef ILIKE '%gist%';
    IF NOT FOUND THEN RAISE EXCEPTION 'buildings geom gist missing'; END IF;

    PERFORM 1 FROM pg_indexes
    WHERE schemaname = 'registry' AND indexname = 'buildings_centroid_idx' AND indexdef ILIKE '%gist%';
    IF NOT FOUND THEN RAISE EXCEPTION 'buildings centroid gist missing'; END IF;

    PERFORM 1 FROM pg_indexes
    WHERE schemaname = 'registry' AND indexname = 'buildings_city_idx' AND indexdef ILIKE '%(city_id)%';
    IF NOT FOUND THEN RAISE EXCEPTION 'buildings city btree missing'; END IF;

    PERFORM 1 FROM pg_indexes
    WHERE schemaname = 'registry' AND indexname = 'pois_geom_idx' AND indexdef ILIKE '%gist%';
    IF NOT FOUND THEN RAISE EXCEPTION 'pois gist missing'; END IF;

    PERFORM 1 FROM pg_indexes
    WHERE schemaname = 'registry' AND indexname = 'pois_plot_idx' AND indexdef ILIKE '%(plot_id)%';
    IF NOT FOUND THEN RAISE EXCEPTION 'pois plot btree missing'; END IF;
END
$check$;

DO $grant$
BEGIN
    EXECUTE 'SET ROLE terra_app';
    PERFORM count(*) FROM registry.buildings;
    BEGIN
        INSERT INTO registry.cities (
            city_id, name, names, admin_level, country, tz, geom, center
        ) VALUES (
            -1, 'nope', '{}'::jsonb, 8, 'HU', 'UTC',
            ST_GeomFromText('MULTIPOLYGON EMPTY', 4326),
            ST_GeomFromText('POINT(0 0)', 4326)
        );
        RAISE EXCEPTION 'terra_app was able to insert into registry.cities';
    EXCEPTION
        WHEN insufficient_privilege THEN
            NULL;
    END;
    EXECUTE 'RESET ROLE';
END
$grant$;

DO $reality$
BEGIN
    EXECUTE 'SET ROLE terra_reality';
    PERFORM count(*) FROM registry.import_meta;
    EXECUTE 'RESET ROLE';
END
$reality$;
