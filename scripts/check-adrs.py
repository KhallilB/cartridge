#!/usr/bin/env python3
"""Validate Cartridge ADRs and ensure docs/adrs/README.md indexes every record."""

from pathlib import Path
import re
import sys

REQUIRED_HEADINGS = [
    "Status",
    "Context",
    "Decision",
    "Options considered",
    "Consequences",
    "Soundness boundary",
    "Threat model",
    "Non-goals",
    "Revisit if",
    "Adoption",
    "Validation",
    "Links",
]


def parse_sections(text: str) -> dict[str, str]:
    sections: dict[str, str] = {}
    current = None
    buf: list[str] = []
    for line in text.splitlines():
        m = re.match(r"^##\s+(.+?)\s*$", line)
        if m:
            if current is not None:
                sections[current] = "\n".join(buf).strip()
            current = m.group(1)
            buf = []
        elif current is not None:
            buf.append(line)
    if current is not None:
        sections[current] = "\n".join(buf).strip()
    return sections


def check_adr(path: Path) -> list[str]:
    errors: list[str] = []
    sections = parse_sections(path.read_text())
    for heading in REQUIRED_HEADINGS:
        if not sections.get(heading):
            errors.append(f"{path.name}: missing or empty '## {heading}'")

    non_goals = sections.get("Non-goals", "")
    bullets = [l for l in non_goals.splitlines() if re.match(r"^\s*[-*]\s+", l)]
    if len(bullets) > 3:
        errors.append(f"{path.name}: '## Non-goals' has {len(bullets)} items (max 3)")

    options = sections.get("Options considered", "")
    opt_bullets = [l for l in options.splitlines() if re.match(r"^\s*[-*]\s+", l)]
    for opt in opt_bullets:
        if "(Chosen)" not in opt and "(Rejected)" not in opt:
            errors.append(f"{path.name}: option missing '(Chosen)' or '(Rejected)' verdict: {opt[:60]}")

    return errors


def main() -> int:
    adr_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("docs/adrs")
    adrs = sorted(adr_dir.glob("ADR-*.md"))
    if not adrs:
        print(f"No ADR-*.md files found in {adr_dir}", file=sys.stderr)
        return 1

    readme = (adr_dir / "README.md").read_text() if (adr_dir / "README.md").exists() else ""
    all_errors: list[str] = []
    for adr in adrs:
        all_errors.extend(check_adr(adr))
        if adr.name not in readme:
            all_errors.append(f"README.md: missing index entry for {adr.name}")

    if all_errors:
        for err in all_errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    print(f"ADR check passed: {len(adrs)} records valid and indexed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
