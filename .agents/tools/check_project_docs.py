#!/usr/bin/env python3
"""Validate project-standard documents and Agent Notes without third-party deps.

Usage:
    python3 check_project_docs.py [ROOT] [--full]

The default mode validates the root entry, links in present governance documents,
placeholder markers, and every Agent Note it finds. --full additionally requires
the complete default standard set created by the project-standards skill.
Exits 0 when there are no errors; warnings do not fail the run.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from datetime import date
from pathlib import Path
from typing import Dict, Iterable, List, Optional, Sequence, Tuple
from urllib.parse import unquote


LIFECYCLES = ("proposed", "implemented", "rejected", "archived")
CLASSES = (
    "architecture",
    "feature",
    "bug-fix",
    "simplification",
    "process",
    "testing",
)
NOTE_NAME_RE = re.compile(r"^(\d{4}-\d{2}-\d{2})-([a-z0-9]+(?:-[a-z0-9]+)*)\.md$")
NOTE_TITLE_RE = re.compile(r"^# Agent Note: \S.*$")
ARCHIVED_LINE_RE = re.compile(r"^Archived: (\d{4}-\d{2}-\d{2})$")
REJECTED_STATUS_RE = re.compile(r"^Status: rejected\s+[—–-]\s+\S")
PLACEHOLDER_RE = re.compile(r"\{\{[^{}]*\}\}")
INLINE_LINK_RE = re.compile(
    r"!?\[[^\]]*\]\(\s*(<[^>]*>|[^)\s]+)(?:\s+[\"'][^\"']*[\"'])?\s*\)"
)
REFERENCE_DEF_RE = re.compile(r"^\s{0,3}\[[^\]]+\]:\s*(\S+)")
FENCE_RE = re.compile(r"^\s*(`{3,}|~{3,})")
INLINE_CODE_RE = re.compile(r"`+[^`]*`+")

FULL_REQUIRED = (
    "AGENTS.md",
    "CLAUDE.md",
    "docs/README.md",
    "docs/project.md",
    "docs/development.md",
    "docs/conventions.md",
    ".agents/notes/README.md",
)

REQUIRED_SECTIONS = {
    "proposed": (
        "Problem",
        "Proposal",
        "Alternatives considered",
        "Acceptance criteria",
        "Risks",
    ),
    "implemented": ("Problem", "Decision", "Alternatives considered", "Consequences"),
    "rejected": ("Problem", "Proposal", "Alternatives considered"),
    "archived": ("Problem", "Decision", "Alternatives considered", "Consequences"),
}
FORBIDDEN_IMPLEMENTED = {
    "proposal",
    "plan",
    "migration plan",
    "acceptance criteria",
}


class Checker:
    def __init__(self, root: Path, full: bool) -> None:
        self.root = root
        self.full = full
        self.errors: List[Tuple[str, str]] = []
        self.warnings: List[Tuple[str, str]] = []
        self.files: List[Path] = []
        self.note_count = 0

    # ---------- reporting ----------

    def rel(self, path: Path) -> str:
        try:
            return path.resolve().relative_to(self.root).as_posix()
        except ValueError:
            return str(path)

    def error(self, path: Path, message: str) -> None:
        self.errors.append((self.rel(path), message))

    def warning(self, path: Path, message: str) -> None:
        self.warnings.append((self.rel(path), message))

    def read(self, path: Path) -> Optional[str]:
        try:
            return path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            self.error(path, f"cannot read as UTF-8: {exc}")
            return None

    # ---------- collection ----------

    def collect(self) -> None:
        candidates: List[Path] = []
        for name in ("AGENTS.md", "CLAUDE.md"):
            path = self.root / name
            if path.is_file():
                candidates.append(path)

        docs = self.root / "docs"
        if docs.is_dir():
            candidates.extend(sorted(p for p in docs.rglob("*.md") if p.is_file()))

        notes = self.root / ".agents" / "notes"
        if notes.is_dir():
            candidates.extend(sorted(p for p in notes.rglob("*.md") if p.is_file()))

        seen = set()
        for path in candidates:
            key = path.resolve()
            if key not in seen:
                seen.add(key)
                self.files.append(path)

    def is_archived(self, path: Path) -> bool:
        parts = path.relative_to(self.root).parts
        return (
            len(parts) >= 5
            and parts[0] == ".agents"
            and parts[1] == "notes"
            and parts[2] == "archived"
        )

    # ---------- required files ----------

    def check_required_files(self) -> None:
        if not (self.root / "AGENTS.md").is_file():
            self.error(self.root / "AGENTS.md", "missing required entry document")
            return

        if not self.full:
            return

        for name in FULL_REQUIRED:
            path = self.root / name
            if not path.is_file():
                self.error(path, "missing required file for --full standard")

    # ---------- placeholders ----------

    def check_placeholders(self) -> None:
        for path in self.files:
            if self.is_archived(path):
                continue
            text = self.read(path)
            if text is None:
                continue
            for match in PLACEHOLDER_RE.finditer(text):
                self.error(
                    path,
                    f"unresolved template placeholder {match.group(0)!r}",
                )

    # ---------- CLAUDE pointer ----------

    def check_claude_pointer(self) -> None:
        path = self.root / "CLAUDE.md"
        if not path.is_file():
            return
        text = self.read(path)
        if text is None:
            return
        if "AGENTS.md" not in text:
            self.error(path, "compatibility pointer does not reference AGENTS.md")
        words = len(text.split())
        if words > 120:
            self.warning(
                path,
                f"pointer is {words} words; move rules into AGENTS.md or their owners",
            )

    # ---------- links ----------

    @staticmethod
    def strip_inline_code(line: str) -> str:
        return INLINE_CODE_RE.sub("", line)

    def check_link_target(self, source: Path, raw_target: str) -> None:
        target = raw_target.strip()
        if not target:
            return
        if target.startswith("<") and target.endswith(">"):
            target = target[1:-1].strip()
        if not target or target.startswith("#"):
            return
        if target.startswith(("/", "\\")) or re.match(r"^[A-Za-z]:[\\/]", target):
            self.error(source, f"absolute local link is not portable: {target}")
            return
        if re.match(r"^[A-Za-z][A-Za-z0-9+.-]*:", target):
            if target.lower().startswith("file:"):
                self.error(source, f"non-portable file URL link: {target}")
            return

        path_part, _, fragment = target.partition("#")
        path_part = path_part.partition("?")[0]
        if not path_part:
            # Same-document fragment; line-number fragments still rot.
            if re.match(r"^L\d+(?:-L\d+)?$", fragment):
                self.error(source, f"line-number link is not durable: {target}")
            return
        if re.match(r"^L\d+(?:-L\d+)?$", fragment):
            self.error(source, f"line-number link is not durable: {target}")

        decoded = unquote(path_part)
        target_path = (source.parent / decoded).resolve()
        try:
            target_path.relative_to(self.root.resolve())
        except ValueError:
            self.error(source, f"link escapes the repository: {target}")
            return
        if not target_path.exists():
            self.error(source, f"broken relative link: {target}")

    def check_links(self, path: Path) -> None:
        if self.is_archived(path):
            return
        text = self.read(path)
        if text is None:
            return

        fence_char: Optional[str] = None
        fence_len = 0
        for line_no, line in enumerate(text.splitlines(), 1):
            fence = FENCE_RE.match(line)
            if fence:
                marker = fence.group(1)
                if fence_char is None:
                    fence_char = marker[0]
                    fence_len = len(marker)
                    continue
                if marker[0] == fence_char and len(marker) >= fence_len:
                    fence_char = None
                    fence_len = 0
                    continue
            if fence_char is not None:
                continue

            cleaned = self.strip_inline_code(line)
            targets = [m.group(1) for m in INLINE_LINK_RE.finditer(cleaned)]
            ref = REFERENCE_DEF_RE.match(cleaned)
            if ref:
                targets.append(ref.group(1))
            for target in targets:
                self.check_link_target(path, target)

    # ---------- Agent Notes ----------

    @staticmethod
    def parse_sections(body: Sequence[str]) -> Dict[str, str]:
        """Return H2 sections; headings inside fenced code are ignored."""
        sections: Dict[str, List[str]] = {}
        current: Optional[str] = None
        fence_char: Optional[str] = None
        fence_len = 0
        for line in body:
            fence = FENCE_RE.match(line)
            if fence:
                marker = fence.group(1)
                if fence_char is None:
                    fence_char = marker[0]
                    fence_len = len(marker)
                elif marker[0] == fence_char and len(marker) >= fence_len:
                    fence_char = None
                    fence_len = 0
                if current is not None:
                    sections[current].append(line)
                continue
            if fence_char is None:
                heading = re.match(r"^(#{1,6})\s+(.*?)\s*$", line)
                if heading:
                    level = len(heading.group(1))
                    title = heading.group(2)
                    if level <= 2:
                        current = title if level == 2 else None
                        if current is not None:
                            sections.setdefault(current, [])
                        continue
            if current is not None:
                sections[current].append(line)
        return {title: "\n".join(lines).strip() for title, lines in sections.items()}

    def validate_note(self, path: Path, lifecycle: str) -> None:
        self.note_count += 1
        name = path.name
        if name == "README.md":
            return
        match = NOTE_NAME_RE.match(name)
        if not match:
            self.error(
                path,
                "note filename must be YYYY-MM-DD-ascii-kebab-slug.md",
            )
            return
        try:
            date.fromisoformat(match.group(1))
        except ValueError:
            self.error(path, f"invalid date in filename: {match.group(1)}")

        text = self.read(path)
        if text is None:
            return
        text = text.lstrip("\ufeff")
        lines = text.splitlines()
        if len(lines) < 5:
            self.error(path, "note is too short to contain the header and body")
            return
        if not NOTE_TITLE_RE.match(lines[0]):
            self.error(path, "first line must be '# Agent Note: <title>'")
        if lines[1] != "":
            self.error(path, "second line must be blank")

        status = lines[2]
        if lifecycle == "proposed":
            if status != "Status: proposed":
                self.error(path, "proposed note requires 'Status: proposed'")
        elif lifecycle in ("implemented", "archived"):
            if status != "Status: implemented":
                self.error(path, f"{lifecycle} note requires 'Status: implemented'")
        elif lifecycle == "rejected":
            if not REJECTED_STATUS_RE.match(status):
                self.error(
                    path,
                    "rejected note requires 'Status: rejected — <one-line reason>'",
                )

        if lifecycle == "archived":
            if len(lines) < 6 or not ARCHIVED_LINE_RE.match(lines[3]):
                self.error(
                    path,
                    "archived note requires 'Archived: YYYY-MM-DD' immediately after Status",
                )
                body_start = 4
            else:
                try:
                    date.fromisoformat(ARCHIVED_LINE_RE.match(lines[3]).group(1))
                except ValueError:
                    self.error(path, "invalid Archived date")
                if lines[4] != "":
                    self.error(path, "blank line required after Archived line")
                body_start = 5
        else:
            if lines[3] != "":
                self.error(path, "blank line required after Status line")
            body_start = 4

        sections = self.parse_sections(lines[body_start:])
        for required in REQUIRED_SECTIONS[lifecycle]:
            if required not in sections:
                self.error(path, f"missing required section '## {required}'")
            elif not sections[required]:
                self.error(path, f"section '## {required}' is empty")

        if lifecycle in ("implemented", "archived"):
            for title in sections:
                normalized = " ".join(title.split()).lower()
                if normalized in FORBIDDEN_IMPLEMENTED:
                    self.error(
                        path,
                        f"implemented note must not contain '## {title}' (spec/plan language)",
                    )

    def check_notes(self) -> None:
        notes = self.root / ".agents" / "notes"
        if not notes.is_dir():
            return

        for path in sorted(notes.rglob("*.md")):
            if not path.is_file():
                continue
            rel_parts = path.relative_to(notes).parts
            if rel_parts == ("README.md",):
                continue
            if len(rel_parts) != 3:
                self.error(
                    path,
                    "note must live directly in .agents/notes/<lifecycle>/<class>/",
                )
                continue
            lifecycle, note_class, _ = rel_parts
            if lifecycle not in LIFECYCLES:
                self.error(path, f"unknown lifecycle directory: {lifecycle}")
                continue
            if note_class not in CLASSES:
                self.error(path, f"unknown note class directory: {note_class}")
                continue
            self.validate_note(path, lifecycle)

    # ---------- budgets ----------

    def check_budgets(self) -> None:
        policy_path = self.root / ".agents" / "docs-policy.json"
        if not policy_path.is_file():
            return
        text = self.read(policy_path)
        if text is None:
            return
        try:
            policy = json.loads(text)
        except json.JSONDecodeError as exc:
            self.error(policy_path, f"invalid JSON: {exc}")
            return
        if not isinstance(policy, dict):
            self.error(policy_path, "policy must be a JSON object")
            return
        budgets = policy.get("max_words", {})
        if not isinstance(budgets, dict):
            self.error(policy_path, "'max_words' must be an object")
            return
        for name, limit in budgets.items():
            if not isinstance(limit, int) or limit <= 0:
                self.error(policy_path, f"invalid max_words limit for {name!r}")
                continue
            target = (self.root / name).resolve()
            try:
                target.relative_to(self.root.resolve())
            except ValueError:
                self.error(policy_path, f"max_words target escapes repository: {name}")
                continue
            if not target.is_file():
                self.error(policy_path, f"max_words target does not exist: {name}")
                continue
            content = self.read(target)
            if content is None:
                continue
            words = len(content.split())
            if words > limit:
                self.error(
                    target,
                    f"{words} words exceeds max_words limit {limit}",
                )

    # ---------- run ----------

    def run(self) -> int:
        if not self.root.is_dir():
            print(f"error: root is not a directory: {self.root}", file=sys.stderr)
            return 2
        self.collect()
        self.check_required_files()
        self.check_placeholders()
        self.check_claude_pointer()
        self.check_notes()
        for path in self.files:
            self.check_links(path)
        self.check_budgets()

        for path, message in self.warnings:
            print(f"{path}: warning: {message}")
        for path, message in self.errors:
            print(f"{path}: error: {message}")
        if self.errors:
            print(
                f"FAILED: {len(self.errors)} error(s), "
                f"{len(self.warnings)} warning(s), "
                f"{len(self.files)} file(s), {self.note_count} note(s)"
            )
            return 1
        print(
            f"OK: {len(self.files)} file(s), {self.note_count} note(s), "
            f"{len(self.warnings)} warning(s)"
        )
        return 0


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(
        description="Validate project-standard documents and Agent Notes."
    )
    parser.add_argument(
        "root",
        nargs="?",
        default=".",
        help="repository root (default: current directory)",
    )
    parser.add_argument(
        "--full",
        action="store_true",
        help="require the complete default standard file set",
    )
    args = parser.parse_args(argv)
    return Checker(Path(args.root).resolve(), args.full).run()


if __name__ == "__main__":
    sys.exit(main())
