"""Extract download decisions. No network."""

from __future__ import annotations

import os
import tempfile
import unittest
from pathlib import Path

from registry_import.download import extract_name, file_md5, parse_md5, should_download


class DownloadTests(unittest.TestCase):
    def test_parse_md5(self) -> None:
        digest = "a" * 32
        self.assertEqual(parse_md5(f"{digest}  hungary-latest.osm.pbf\n"), digest)
        self.assertEqual(parse_md5(f"# comment\n{digest.upper()}\n"), digest)
        self.assertIsNone(parse_md5(""))
        self.assertIsNone(parse_md5("not-a-hash  file\n"))

    def test_should_download(self) -> None:
        digest = "b" * 32
        self.assertFalse(should_download(digest, digest.upper()))
        self.assertTrue(should_download(digest, "c" * 32))
        self.assertTrue(should_download(None, digest))
        self.assertTrue(should_download(digest, None))

    def test_file_md5(self) -> None:
        with tempfile.NamedTemporaryFile(delete=False) as handle:
            handle.write(b"terrastead")
            path = Path(handle.name)
        try:
            self.assertEqual(len(file_md5(path)), 32)
        finally:
            path.unlink()

    def test_extract_name(self) -> None:
        previous = os.environ.get("OSM_EXTRACT_NAME")
        try:
            os.environ["OSM_EXTRACT_NAME"] = "monaco"
            self.assertEqual(extract_name(), "monaco")
            os.environ["OSM_EXTRACT_NAME"] = "a/b"
            with self.assertRaises(SystemExit):
                extract_name()
        finally:
            if previous is None:
                os.environ.pop("OSM_EXTRACT_NAME", None)
            else:
                os.environ["OSM_EXTRACT_NAME"] = previous


if __name__ == "__main__":
    unittest.main()
