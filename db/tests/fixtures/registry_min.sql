-- Minimal registry rows for scratch test databases (never the real `terra` DB).
-- Same shape as services/registry/post.sql builds. Run as a superuser, or as a
-- member of terra_registry, after the migrations. Idempotent.
--   psql -v ON_ERROR_STOP=1 -d terra_test -f db/tests/fixtures/registry_min.sql
--
-- City 1000001 "Testville" (and city 37244 "Livetown", no buildings), with three buildings w9000001..3 (w9000001 and
-- w9000002 residential, w9000003 commercial) and one POI.

set role terra_registry;

create table if not exists registry.cities (
    city_id bigint primary key,
    name text not null,
    names jsonb not null default '{}',
    admin_level smallint not null,
    country char(2) not null,
    tz text not null,
    population integer,
    geom geometry(MultiPolygon, 4326) not null,
    center geometry(Point, 4326) not null
);

create table if not exists registry.buildings (
    plot_id text primary key,
    geom geometry(MultiPolygon, 4326) not null,
    centroid geometry(Point, 4326) not null,
    area_m2 real not null,
    height_m real,
    levels smallint,
    building_tag text,
    kind text not null,
    category text,
    civic_kind text,
    city_id bigint,
    landuse text,
    address text,
    base_m real,
    slope_deg real,
    buildable boolean,
    osm_version integer not null,
    in_water boolean not null default false,
    constraint buildings_kind_chk check (
        kind in ('residential', 'commercial', 'mixed', 'civic', 'industrial', 'other')
    ),
    constraint buildings_plot_chk check (plot_id ~ '^[wr][0-9]+$')
);
create index if not exists buildings_geom_idx on registry.buildings using gist (geom);
create index if not exists buildings_city_idx on registry.buildings (city_id);

create table if not exists registry.pois (
    poi_id text primary key,
    plot_id text,
    geom geometry(Point, 4326) not null,
    name text,
    names jsonb not null default '{}',
    osm_key text not null,
    osm_value text not null,
    category text,
    civic_kind text,
    constraint pois_id_chk check (poi_id ~ '^[nwr][0-9]+$')
);
create index if not exists pois_geom_idx on registry.pois using gist (geom);

create table if not exists registry.import_meta (
    key text primary key,
    value text
);

insert into registry.cities (city_id, name, admin_level, country, tz, population, geom, center)
values (
    1000001, 'Testville', 8, 'HU', 'UTC', 10000,
    st_multi(st_makeenvelope(19.00, 47.45, 19.10, 47.55, 4326)),
    st_setsrid(st_makepoint(19.05, 47.50), 4326)
) on conflict do nothing;

-- City 37244 "Livetown": the city of crates/tick/tests/live_hours.rs.
insert into registry.cities (city_id, name, admin_level, country, tz, population, geom, center)
values (
    37244, 'Livetown', 8, 'HU', 'Europe/Budapest', 50000,
    st_multi(st_makeenvelope(19.03, 47.49, 19.06, 47.51, 4326)),
    st_setsrid(st_makepoint(19.0405, 47.5005), 4326)
) on conflict do nothing;

insert into registry.buildings
    (plot_id, geom, centroid, area_m2, height_m, levels, building_tag, kind, category,
     city_id, address, buildable, osm_version)
select b.plot_id,
       st_multi(st_makeenvelope(b.lon, b.lat, b.lon + 0.0002, b.lat + 0.0002, 4326)),
       st_setsrid(st_makepoint(b.lon + 0.0001, b.lat + 0.0001), 4326),
       b.area, 9, 3, b.tag, b.kind, b.cat, 1000001, b.plot_id || ' Test St', true, 1
from (values
    ('w9000001', 19.0500, 47.5000, 300::real, 'apartments', 'residential', null::text),
    ('w9000002', 19.0510, 47.5000, 250::real, 'house', 'residential', null::text),
    ('w9000003', 19.0520, 47.5000, 400::real, 'retail', 'commercial', 'groceries')
) as b(plot_id, lon, lat, area, tag, kind, cat)
on conflict do nothing;

insert into registry.pois (poi_id, plot_id, geom, name, osm_key, osm_value, category)
values ('n9000001', 'w9000003', st_setsrid(st_makepoint(19.0521, 47.5001), 4326),
        'Test Shop', 'shop', 'supermarket', 'groceries')
on conflict do nothing;

insert into registry.import_meta (key, value)
values ('bbox', '19.000000,47.450000,19.100000,47.550000')
on conflict do nothing;

grant select on registry.import_meta to terra_reality;
reset role;
