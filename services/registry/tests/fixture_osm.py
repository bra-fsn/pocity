"""Write a small OSM XML extract that exercises the registry import.

Coordinates are real places so Terrarium slope sampling is meaningful:
Budapest, the Buda Hills, the Danube, and a second country with no
admin_level 8. Run it with a path under /tmp; it does not download anything.
"""

from __future__ import annotations

import sys
from pathlib import Path


def _esc(value: str) -> str:
    return (
        value.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
    )


class Document:
    def __init__(self) -> None:
        self._nodes: list[str] = []
        self._ways: list[str] = []
        self._rels: list[str] = []
        self._next_node = 1

    def node(
        self,
        lon: float,
        lat: float,
        tags: dict[str, str] | None = None,
        node_id: int | None = None,
    ) -> int:
        if node_id is None:
            node_id = self._next_node
            self._next_node += 1
        else:
            self._next_node = max(self._next_node, node_id + 1)
        body = ""
        if tags:
            inner = "".join(f'<tag k="{_esc(k)}" v="{_esc(v)}"/>' for k, v in tags.items())
            body = f">{inner}</node>"
            line = (
                f'<node id="{node_id}" lat="{lat:.7f}" lon="{lon:.7f}" '
                f'version="1" timestamp="2026-06-01T00:00:00Z"{body}'
            )
        else:
            line = (
                f'<node id="{node_id}" lat="{lat:.7f}" lon="{lon:.7f}" '
                f'version="1" timestamp="2026-06-01T00:00:00Z"/>'
            )
        self._nodes.append(line)
        return node_id

    def way(self, way_id: int, refs: list[int], tags: dict[str, str]) -> int:
        nds = "".join(f'<nd ref="{ref}"/>' for ref in refs)
        tag_xml = "".join(f'<tag k="{_esc(k)}" v="{_esc(v)}"/>' for k, v in tags.items())
        self._ways.append(
            f'<way id="{way_id}" version="1" timestamp="2026-06-01T00:00:00Z">'
            f"{nds}{tag_xml}</way>"
        )
        return way_id

    def ring(self, west: float, south: float, east: float, north: float, way_id: int, tags: dict[str, str]) -> int:
        sw = self.node(west, south)
        se = self.node(east, south)
        ne = self.node(east, north)
        nw = self.node(west, north)
        return self.way(way_id, [sw, se, ne, nw, sw], tags)

    def relation(
        self,
        relation_id: int,
        members: list[tuple[str, int, str]],
        tags: dict[str, str],
    ) -> int:
        member_xml = "".join(
            f'<member type="{kind}" ref="{ref}" role="{role}"/>' for kind, ref, role in members
        )
        tag_xml = "".join(f'<tag k="{_esc(k)}" v="{_esc(v)}"/>' for k, v in tags.items())
        self._rels.append(
            f'<relation id="{relation_id}" version="1" timestamp="2026-06-01T00:00:00Z">'
            f"{member_xml}{tag_xml}</relation>"
        )
        return relation_id

    def write(self, path: Path) -> None:
        lines = [
            '<?xml version="1.0" encoding="UTF-8"?>',
            '<osm version="0.6" generator="terrastead-fixture">',
            *self._nodes,
            *self._ways,
            *self._rels,
            "</osm>",
            "",
        ]
        path.write_text("\n".join(lines), encoding="utf-8")


def _box(lon: float, lat: float, width: float = 0.00040, height: float = 0.00027) -> tuple[float, float, float, float]:
    return (lon - width / 2, lat - height / 2, lon + width / 2, lat + height / 2)


def build(path: Path) -> None:
    doc = Document()

    def admin(relation_id: int, way_id: int, box: tuple[float, float, float, float], tags: dict[str, str]) -> None:
        doc.ring(*box, way_id, {})
        doc.relation(relation_id, [("way", way_id, "outer")], tags)

    admin(
        1001,
        6001,
        (18.85, 47.45, 19.15, 47.65),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "2",
            "name": "Hungary",
            "ISO3166-1": "HU",
        },
    )
    admin(
        1002,
        6002,
        (18.94, 47.45, 19.12, 47.55),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "6",
            "name": "Budapest",
            "name:de": "Ofen",
            "population": "1752000",
        },
    )
    # Point the city at its district. Selection itself uses containment.
    doc._rels[-1] = doc._rels[-1].replace(
        "<tag ",
        '<member type="relation" ref="1003" role="subarea"/><tag ',
        1,
    )
    admin(
        1003,
        6003,
        (19.03, 47.49, 19.06, 47.52),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "9",
            "name": "Belváros",
        },
    )
    admin(
        1004,
        6004,
        (18.88, 47.58, 18.95, 47.64),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "6",
            "name": "Pest",
        },
    )
    admin(
        1005,
        6005,
        (18.90, 47.60, 18.93, 47.63),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "8",
            "name": "Pilisvörösvár",
            "population": "14000",
        },
    )
    admin(
        2001,
        6006,
        (16.36, 48.20, 16.40, 48.24),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "2",
            "name": "Testland",
            "ISO3166-1": "AT",
        },
    )
    admin(
        2002,
        6007,
        (16.37, 48.21, 16.39, 48.23),
        {
            "type": "boundary",
            "boundary": "administrative",
            "admin_level": "7",
            "name": "Teststadt",
            "population": "12000",
        },
    )

    doc.node(19.040, 47.500, {"place": "city", "name": "Budapest"})
    doc.node(18.910, 47.615, {"place": "town", "name": "Pilisvörösvár"})
    doc.node(16.380, 48.220, {"place": "city", "name": "Teststadt"})

    buildings: list[tuple[int, tuple[float, float, float, float], dict[str, str]]] = [
        (
            24435121,
            _box(19.0456, 47.5070),
            {
                "building": "office",
                "office": "government",
                "height": "96",
                "name": "Országház",
                "addr:street": "Kossuth Lajos tér",
                "addr:housenumber": "1-3",
            },
        ),
        (
            3001,
            _box(19.0550, 47.4920),
            {
                "building": "retail",
                "addr:street": "Váci utca",
                "addr:housenumber": "10",
            },
        ),
        (3002, _box(19.0500, 47.4950), {"building": "house"}),
        (3003, _box(19.0480, 47.4980), {"building": "apartments", "building:levels": "5"}),
        (3004, _box(18.9600, 47.4800), {"building": "industrial"}),
        (3005, (18.9550, 47.5140, 18.9650, 47.5210), {"building": "house"}),
        (3006, _box(19.0470, 47.4770), {"building": "yes"}),
        (3007, _box(19.0520, 47.5000), {"building": "yes"}),
        (3008, _box(19.0700, 47.5000), {"building": "yes"}),
        (3009, _box(19.2000, 47.5000), {"building": "yes"}),
        (3010, _box(19.0610, 47.5050), {"building": "commercial"}),
        (3011, _box(19.0620, 47.5080), {"building": "hotel"}),
        (3012, _box(19.0580, 47.5020), {"building": "retail"}),
        (3013, _box(19.0640, 47.5030), {"building": "retail"}),
    ]
    for way_id, box, tags in buildings:
        doc.ring(*box, way_id, tags)

    doc.ring(19.040, 47.470, 19.055, 47.485, 5001, {"natural": "water", "water": "river"})
    doc.ring(19.0546, 47.4917, 19.0554, 47.4923, 5002, {"landuse": "commercial"})
    doc.ring(19.0496, 47.4947, 19.0504, 47.4953, 5003, {"landuse": "residential"})
    doc.ring(18.9590, 47.4795, 18.9610, 47.4805, 5004, {"landuse": "industrial"})

    school_box = _box(19.0720, 47.5100)
    doc.ring(*school_box, 4002, {})
    doc.relation(
        4001,
        [("way", 4002, "outer")],
        {"type": "multipolygon", "building": "school", "amenity": "school", "name": "Iskola"},
    )

    # Restaurant node sits about 3 m east of w3008's east edge (19.0702).
    doc.node(19.07024, 47.5000, {"amenity": "restaurant", "name": "Étterem"}, node_id=503)
    doc.node(19.05505, 47.49205, {"amenity": "cafe", "name": "Váci Cafe", "name:de": "Kaffee"}, node_id=500)
    doc.node(19.05005, 47.49505, {"amenity": "cafe", "name": "House Cafe"}, node_id=501)
    doc.node(19.05205, 47.50005, {"shop": "supermarket", "name": "Bolt"}, node_id=502)
    doc.node(19.06105, 47.50505, {"amenity": "bar", "name": "Bar"}, node_id=504)
    doc.node(19.06205, 47.50805, {"tourism": "hotel", "name": "Hotel"}, node_id=505)
    doc.node(19.05805, 47.50205, {"amenity": "pharmacy", "name": "Gyógyszertár"}, node_id=506)
    doc.node(
        19.06405,
        47.50305,
        {"amenity": "cafe", "shop": "supermarket", "name": "Mixed"},
        node_id=507,
    )
    doc.node(19.0800, 47.4900, {"amenity": "cafe", "name": "Lonely"}, node_id=508)

    doc.write(path)


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit("usage: fixture_osm.py OUTPUT.osm")
    build(Path(sys.argv[1]))


if __name__ == "__main__":
    main()
