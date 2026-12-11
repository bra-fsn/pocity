-- Budapest rows for the api's ignored tests (never the real `terra` DB).
-- Run after registry_min.sql, as a superuser or a member of terra_registry.
-- Idempotent.
--   psql -v ON_ERROR_STOP=1 -d terra_test -f db/tests/fixtures/registry_api.sql
--
-- City 1244004 "Budapest" with buildings w1..w20 near 19.04E 47.50N:
-- w1..w10 apartments (residential), w11..w17 houses, w18..w20 retail
-- (commercial), and one cafe POI so a barista finds a workplace.

set role terra_registry;

insert into registry.cities (city_id, name, admin_level, country, tz, population, geom, center)
values (
    1244004, 'Budapest', 6, 'HU', 'Europe/Budapest', 1700000,
    st_multi(st_makeenvelope(18.90, 47.35, 19.30, 47.65, 4326)),
    st_setsrid(st_makepoint(19.0408, 47.4979), 4326)
) on conflict do nothing;

insert into registry.buildings
    (plot_id, geom, centroid, area_m2, height_m, levels, building_tag, kind, category,
     city_id, address, buildable, osm_version, slope_deg)
select 'w' || n,
       st_multi(st_makeenvelope(19.0400 + n * 0.001, 47.4990, 19.0402 + n * 0.001, 47.4992, 4326)),
       st_setsrid(st_makepoint(19.0401 + n * 0.001, 47.4991), 4326),
       case when n <= 10 then 800 else 200 end, 
       case when n <= 10 then 24 else 8 end,
       case when n <= 10 then 7 else 2 end,
       case when n <= 10 then 'apartments' when n <= 17 then 'house' else 'retail' end,
       case when n <= 17 then 'residential' else 'commercial' end,
       case when n <= 17 then null else 'groceries' end,
       1244004, 'w' || n || ' Test Street', true, 1, 1.0
from generate_series(1, 20) as n
on conflict do nothing;

insert into registry.pois (poi_id, plot_id, geom, name, osm_key, osm_value, category)
values ('n9100001', 'w19', st_setsrid(st_makepoint(19.0592, 47.4991), 4326),
        'Test Cafe', 'amenity', 'cafe', 'cafe')
on conflict do nothing;

reset role;
