#!/usr/bin/env python3
"""Documentation accuracy checks (issue #1118).

Verifies that the written specification still matches the code, using only
the standard library so it can run anywhere Python 3 does:

1. Every contract constant listed in the spec table in
   ``docs/SECURITY_AND_VALIDATION.md`` has the same value in
   ``contracts/safe-haven/src/constants.rs`` (and in ``validation.rs`` for
   the input-validation limits).
2. Every error code listed in that table exists in ``errors.rs`` with the
   same discriminant, and no discriminant is assigned to two different
   error names *within the documented set*.
3. Every function documented with a ``### name(...)`` heading in
   ``docs/API.md`` exists as a ``pub fn`` in ``contract.rs``.
4. Files and symbols referenced by ``docs/KEY_MANAGEMENT.md`` exist.
5. Relative Markdown links in the checked documents resolve to real files.
6. ``SECURITY.md`` does not publish a placeholder (``example.com``)
   reporting address.

Exit code 0 means the documentation matches; 1 prints every mismatch.
Run directly, or via ``python3 -m unittest tests.test_documentation``.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC_DOC = ROOT / "docs" / "SECURITY_AND_VALIDATION.md"
API_DOC = ROOT / "docs" / "API.md"
KEY_DOC = ROOT / "docs" / "KEY_MANAGEMENT.md"
SECURITY_DOC = ROOT / "SECURITY.md"
CONSTANTS_RS = ROOT / "contracts" / "safe-haven" / "src" / "constants.rs"
VALIDATION_RS = ROOT / "contracts" / "safe-haven" / "src" / "validation.rs"
ERRORS_RS = ROOT / "contracts" / "safe-haven" / "src" / "errors.rs"
CONTRACT_RS = ROOT / "contracts" / "safe-haven" / "src" / "contract.rs"
KEY_MANAGEMENT_RS = ROOT / "services" / "src" / "key_management.rs"


def _read(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def rust_constants(*paths: Path) -> dict[str, int]:
    """First integer literal assigned to each ``pub const NAME``."""
    found: dict[str, int] = {}
    pattern = re.compile(
        r"pub const ([A-Z][A-Z0-9_]*)\s*:\s*(?:i128|u64|u32|usize)\s*=\s*([0-9][0-9_]*)\s*;"
    )
    for path in paths:
        for name, value in pattern.findall(_read(path)):
            found.setdefault(name, int(value.replace("_", "")))
    return found


def rust_error_codes(path: Path = ERRORS_RS) -> dict[str, int]:
    """Variant name -> discriminant for simple ``Name = N,`` lines."""
    pattern = re.compile(r"^\s{4}([A-Z][A-Za-z0-9]*)\s*=\s*(\d+),", re.MULTILINE)
    codes: dict[str, int] = {}
    for name, value in pattern.findall(_read(path)):
        codes.setdefault(name, int(value))
    return codes


def spec_table_rows(doc: Path = SPEC_DOC) -> list[tuple[str, str]]:
    """Rows of the form ``| `NAME` | value | ... |`` from the spec doc."""
    rows = []
    for line in _read(doc).splitlines():
        match = re.match(r"\|\s*`([A-Za-z][A-Za-z0-9_]*)`\s*\|\s*([0-9][0-9_]*)\s*\|", line)
        if match:
            rows.append((match.group(1), match.group(2)))
    return rows


def check_spec_constants() -> list[str]:
    problems = []
    constants = rust_constants(CONSTANTS_RS, VALIDATION_RS)
    errors = rust_error_codes()
    seen_codes: dict[int, str] = {}
    rows = spec_table_rows()
    if not rows:
        return [f"no spec table rows found in {SPEC_DOC.relative_to(ROOT)}"]
    for name, documented in rows:
        value = int(documented.replace("_", ""))
        if name in constants:
            if constants[name] != value:
                problems.append(
                    f"{name}: documented {value} but code has {constants[name]}"
                )
        elif name in errors:
            if errors[name] != value:
                problems.append(
                    f"{name}: documented error code {value} but code has {errors[name]}"
                )
            other = seen_codes.setdefault(value, name)
            if other != name:
                problems.append(
                    f"error code {value} is documented for both {other} and {name}"
                )
        else:
            problems.append(f"{name}: documented but not found in the code")
    return problems


def check_api_functions() -> list[str]:
    documented = re.findall(r"^###\s+([a-z][a-z0-9_]*)\(", _read(API_DOC), re.MULTILINE)
    implemented = set(re.findall(r"pub fn ([a-z][a-z0-9_]*)\(", _read(CONTRACT_RS)))
    return [
        f"docs/API.md documents {name}() but contract.rs has no such pub fn"
        for name in sorted(set(documented) - implemented)
    ]


def check_key_management_doc() -> list[str]:
    problems = []
    text = _read(KEY_DOC)
    if not KEY_MANAGEMENT_RS.exists():
        return ["docs/KEY_MANAGEMENT.md points at a missing key_management.rs"]
    code = _read(KEY_MANAGEMENT_RS)
    for symbol in ("HsmKeyProvider", "KeyRepository", "KeyAuditSink",
                   "run_rotation_scheduler", "derive_password_key",
                   "generate_password_salt"):
        if symbol in text and symbol not in code:
            problems.append(f"docs/KEY_MANAGEMENT.md mentions {symbol}, absent from code")
    return problems


def check_relative_links() -> list[str]:
    problems = []
    for doc in (SPEC_DOC, KEY_DOC, SECURITY_DOC):
        # Ignore fenced code blocks: templates inside them contain
        # placeholder links that are not real references.
        text = re.sub(r"```.*?```", "", _read(doc), flags=re.DOTALL)
        for target in re.findall(r"\]\(([^)]+)\)", text):
            target = target.split("#", 1)[0].strip()
            if not target or "://" in target or target.startswith("mailto:"):
                continue
            if not (doc.parent / target).exists():
                problems.append(
                    f"{doc.relative_to(ROOT)} links to missing file {target}"
                )
    return problems


def check_security_contact() -> list[str]:
    if "example.com" in _read(SECURITY_DOC):
        return ["SECURITY.md publishes a placeholder example.com reporting address"]
    return []


CHECKS = (
    check_spec_constants,
    check_api_functions,
    check_key_management_doc,
    check_relative_links,
    check_security_contact,
)


def main() -> int:
    problems: list[str] = []
    for check in CHECKS:
        problems.extend(check())
    if problems:
        print("Documentation does not match the code:")
        for problem in problems:
            print(f"  - {problem}")
        return 1
    print("Documentation matches the code (constants, error codes, API, links).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
