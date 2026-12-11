-- Flex import into staging tables. Final registry tables are built by post.sql.
--
-- POI keys come from POI_KEYS_FILE (one key per line), written from
-- config/businesses.yaml plus the fixed civic keys. Defaults cover the
-- tags the import always keeps.

local schema = 'registry'

local function empty_indexes()
    return {}
end

local buildings = osm2pgsql.define_table({
    name = '_b',
    schema = schema,
    ids = { type = 'any', id_column = 'osm_id', type_column = 'osm_type' },
    columns = {
        { column = 'geom', type = 'multipolygon', projection = 4326, not_null = true },
        { column = 'building', type = 'text' },
        { column = 'height_m', type = 'real' },
        { column = 'levels', type = 'smallint' },
        { column = 'addr_street', type = 'text' },
        { column = 'addr_housenumber', type = 'text' },
        { column = 'osm_version', type = 'int', not_null = true },
    },
    indexes = empty_indexes(),
})

local pois = osm2pgsql.define_table({
    name = '_p',
    schema = schema,
    ids = { type = 'any', id_column = 'osm_id', type_column = 'osm_type' },
    columns = {
        { column = 'geom', type = 'point', projection = 4326, not_null = true },
        { column = 'name', type = 'text' },
        { column = 'names', type = 'jsonb', not_null = true },
        { column = 'tags', type = 'jsonb', not_null = true },
        { column = 'osm_version', type = 'int', not_null = true },
    },
    indexes = empty_indexes(),
})

local admin = osm2pgsql.define_table({
    name = '_admin',
    schema = schema,
    ids = { type = 'any', id_column = 'osm_id', type_column = 'osm_type' },
    columns = {
        { column = 'geom', type = 'multipolygon', projection = 4326, not_null = true },
        { column = 'name', type = 'text' },
        { column = 'names', type = 'jsonb', not_null = true },
        { column = 'admin_level', type = 'smallint', not_null = true },
        { column = 'population', type = 'int' },
        { column = 'iso3166_1', type = 'text' },
        { column = 'iso3166_2', type = 'text' },
        { column = 'subareas', type = 'jsonb', not_null = true },
    },
    indexes = empty_indexes(),
})

local landuse = osm2pgsql.define_table({
    name = '_landuse',
    schema = schema,
    ids = { type = 'any', id_column = 'osm_id', type_column = 'osm_type' },
    columns = {
        { column = 'landuse', type = 'text', not_null = true },
        { column = 'geom', type = 'multipolygon', projection = 4326, not_null = true },
    },
    indexes = empty_indexes(),
})

local water = osm2pgsql.define_table({
    name = '_water',
    schema = schema,
    ids = { type = 'any', id_column = 'osm_id', type_column = 'osm_type' },
    columns = {
        { column = 'geom', type = 'multipolygon', projection = 4326, not_null = true },
    },
    indexes = empty_indexes(),
})

local places = osm2pgsql.define_table({
    name = '_place',
    schema = schema,
    ids = { type = 'node', id_column = 'osm_id' },
    columns = {
        { column = 'name', type = 'text' },
        { column = 'place', type = 'text', not_null = true },
        { column = 'geom', type = 'point', projection = 4326, not_null = true },
    },
    indexes = empty_indexes(),
})

local DEFAULT_KEYS = {
    amenity = true,
    shop = true,
    tourism = true,
    leisure = true,
    office = true,
    craft = true,
    healthcare = true,
}

local function load_poi_keys()
    local keys = {}
    for key, _ in pairs(DEFAULT_KEYS) do
        keys[key] = true
    end
    local path = os.getenv('POI_KEYS_FILE')
    if not path or path == '' then
        return keys
    end
    local handle = io.open(path, 'r')
    if not handle then
        return keys
    end
    for line in handle:lines() do
        if line ~= '' and not line:match('^#') then
            keys[line] = true
        end
    end
    handle:close()
    return keys
end

local poi_keys = load_poi_keys()

local function version_of(object)
    return object.version or 0
end

local function names_of(tags)
    local names = {}
    for key, value in pairs(tags) do
        local lang = key:match('^name:([a-z][a-z][a-z]?)$')
        if not lang then
            lang = key:match('^name:([a-z][a-z][a-z]?%-[A-Za-z]+)$')
        end
        if lang and type(value) == 'string' then
            names[lang] = value
        end
    end
    return names
end

local function parse_meters(value)
    if not value then
        return nil
    end
    local num, rest = value:match('^%s*([%+%-]?%d+%.?%d*)%s*(.*)$')
    if not num then
        return nil
    end
    local meters = tonumber(num)
    if not meters or meters <= 0 or meters > 2000 then
        return nil
    end
    local unit = rest:lower()
    if unit:find('ft', 1, true) or unit:find('feet', 1, true) or unit:find("'", 1, true) or unit:find('′', 1, true) then
        meters = meters * 0.3048
    end
    return meters
end

local function parse_levels(value)
    if not value then
        return nil
    end
    local num = value:match('^%s*(%d+)')
    if not num then
        return nil
    end
    local levels = tonumber(num)
    if not levels or levels > 500 then
        return nil
    end
    return levels
end

local function height_and_levels(tags)
    local levels = parse_levels(tags['building:levels'])
    local height = parse_meters(tags.height)
    if not height and levels then
        height = levels * 3.2
    end
    return height, levels
end

local function parse_population(value)
    if not value then
        return nil
    end
    local digits = value:gsub('[^0-9]', '')
    if digits == '' then
        return nil
    end
    local population = tonumber(digits)
    if not population or population > 2000000000 then
        return nil
    end
    return math.floor(population)
end

local function admin_level_of(tags)
    local level = tonumber(tags.admin_level)
    if not level or level ~= math.floor(level) or level < 2 or level > 10 then
        return nil
    end
    return level
end

local function poi_tags_of(tags)
    local out = {}
    local count = 0
    for key, _ in pairs(poi_keys) do
        local value = tags[key]
        if type(value) == 'string' and value ~= '' then
            out[key] = value
            count = count + 1
        end
    end
    if count == 0 then
        return nil
    end
    return out
end

local function is_water(tags)
    if tags.natural == 'water' or tags.natural == 'bay' then
        return true
    end
    if tags.waterway == 'riverbank' then
        return true
    end
    if tags.landuse == 'reservoir' then
        return true
    end
    if tags.water and tags.water ~= '' then
        return true
    end
    return false
end

local function area_geom(object)
    local geom = object:as_multipolygon()
    if geom == nil or geom:is_null() then
        return nil
    end
    return geom
end

local function poi_point(object)
    if object.type == 'node' then
        local geom = object:as_point()
        if geom == nil or geom:is_null() then
            return nil
        end
        return geom
    end
    local geom
    if object.type == 'way' and not object.is_closed then
        geom = object:as_linestring()
    else
        geom = object:as_multipolygon()
    end
    if geom == nil or geom:is_null() then
        return nil
    end
    local point = geom:centroid()
    if point == nil or point:is_null() then
        return nil
    end
    return point
end

local function insert_building(object)
    if not object.tags.building or object.tags.building == 'no' then
        return
    end
    if object.type == 'way' and not object.is_closed then
        return
    end
    local geom = area_geom(object)
    if not geom then
        return
    end
    local height, levels = height_and_levels(object.tags)
    buildings:insert({
        geom = geom,
        building = object.tags.building,
        height_m = height,
        levels = levels,
        addr_street = object.tags['addr:street'],
        addr_housenumber = object.tags['addr:housenumber'],
        osm_version = version_of(object),
    })
end

local function insert_poi(object)
    local tags = poi_tags_of(object.tags)
    if not tags then
        return
    end
    local geom = poi_point(object)
    if not geom then
        return
    end
    pois:insert({
        geom = geom,
        name = object.tags.name,
        names = names_of(object.tags),
        tags = tags,
        osm_version = version_of(object),
    })
end

local function insert_admin(object)
    if object.tags.boundary ~= 'administrative' then
        return
    end
    local level = admin_level_of(object.tags)
    if not level then
        return
    end
    if object.type == 'way' and not object.is_closed then
        return
    end
    local geom = area_geom(object)
    if not geom then
        return
    end
    local subs = {}
    if object.members then
        for _, member in ipairs(object.members) do
            if member.type == 'r' and member.role == 'subarea' then
                subs[#subs + 1] = member.ref
            end
        end
    end
    admin:insert({
        geom = geom,
        name = object.tags.name,
        names = names_of(object.tags),
        admin_level = level,
        population = parse_population(object.tags.population),
        iso3166_1 = object.tags['ISO3166-1'] or object.tags['ISO3166-1:alpha2'],
        iso3166_2 = object.tags['ISO3166-2'],
        subareas = subs,
    })
end

local function insert_landuse(object)
    if not object.tags.landuse or object.tags.landuse == '' then
        return
    end
    if object.type == 'way' and not object.is_closed then
        return
    end
    local geom = area_geom(object)
    if not geom then
        return
    end
    landuse:insert({
        landuse = object.tags.landuse,
        geom = geom,
    })
end

local function insert_water(object)
    if not is_water(object.tags) then
        return
    end
    if object.type == 'way' and not object.is_closed then
        return
    end
    local geom = area_geom(object)
    if not geom then
        return
    end
    water:insert({ geom = geom })
end

local function insert_place(object)
    local place = object.tags.place
    if place ~= 'city' and place ~= 'town' and place ~= 'village' then
        return
    end
    local geom = object:as_point()
    if geom == nil or geom:is_null() then
        return
    end
    places:insert({
        name = object.tags.name,
        place = place,
        geom = geom,
    })
end

function osm2pgsql.process_node(object)
    insert_poi(object)
    insert_place(object)
end

function osm2pgsql.process_way(object)
    insert_building(object)
    insert_poi(object)
    insert_admin(object)
    insert_landuse(object)
    insert_water(object)
end

function osm2pgsql.process_relation(object)
    insert_building(object)
    insert_poi(object)
    insert_admin(object)
    insert_landuse(object)
    insert_water(object)
end
