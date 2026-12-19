"""Documentation tests (issue #1118): the spec must match the code.

Run from the repository root with either of:

    python3 -m unittest tests.test_documentation
    python3 scripts/check_documentation.py
"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

import check_documentation as docs  # noqa: E402


class DocumentationAccuracyTest(unittest.TestCase):
    def test_spec_constants_and_error_codes_match_code(self):
        self.assertEqual(docs.check_spec_constants(), [])

    def test_documented_api_functions_exist(self):
        self.assertEqual(docs.check_api_functions(), [])

    def test_key_management_doc_references_exist(self):
        self.assertEqual(docs.check_key_management_doc(), [])

    def test_relative_links_resolve(self):
        self.assertEqual(docs.check_relative_links(), [])

    def test_no_placeholder_security_contact(self):
        self.assertEqual(docs.check_security_contact(), [])

    def test_spec_table_is_not_empty(self):
        # Guards against the checks above passing vacuously if the table
        # format changes and no rows are parsed any more.
        self.assertGreaterEqual(len(docs.spec_table_rows()), 10)


if __name__ == "__main__":
    unittest.main()
