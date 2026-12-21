"""MkDocs hooks for Tachyon documentation.

Keeps docs/ru/*.md and docs/en/*.md cleanly readable both on GitHub
and when built with MkDocs Material + mkdocs-static-i18n (--strict).
"""

from __future__ import annotations

import re

_ALERT_MAP = {
    "NOTE": "note",
    "TIP": "tip",
    "IMPORTANT": "info",
    "WARNING": "warning",
    "CAUTION": "danger",
}

_TOP_NAV_RE = re.compile(
    r"^\s*\[(?:English|Русский)\]\(\.\./(?:en|ru)/[^)]+\)\s*\|\s*\[(?:К оглавлению|Back to Index)\]\(README\.md\)\s*\n+",
    re.MULTILINE,
)

_BOTTOM_NAV_RE = re.compile(
    r"\n+---[ \t]*\n+\[(?:Предыдущая|Previous|К оглавлению|Back to Index):?[^\]\n]*\]\([^)\n]+\)(?:[ \t]*\|[ \t]*\[[^\]\n]*\]\([^)\n]+\))*[ \t]*$",
    re.MULTILINE,
)

_ALERT_START_RE = re.compile(r"^>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*$")


def _convert_github_alerts(lines: list[str]) -> list[str]:
    out: list[str] = []
    in_fence = False
    i = 0
    n = len(lines)

    while i < n:
        line = lines[i]
        stripped = line.lstrip()
        if stripped.startswith("```") or stripped.startswith("~~~"):
            in_fence = not in_fence
            out.append(line)
            i += 1
            continue

        if not in_fence:
            m = _ALERT_START_RE.match(line.rstrip("\r\n"))
            if m:
                kind = _ALERT_MAP[m.group(1)]
                out.append(f"!!! {kind}\n")
                i += 1
                while i < n and lines[i].lstrip().startswith(">"):
                    body = re.sub(r"^>\s?", "", lines[i].rstrip("\r\n"))
                    out.append(f"    {body}\n" if body else "\n")
                    i += 1
                if i < n and lines[i].strip():
                    out.append("\n")
                continue

        out.append(line)
        i += 1

    return out


def _rewrite_paths_outside_fences(markdown: str) -> str:
    lines = markdown.splitlines(keepends=True)
    lines = _convert_github_alerts(lines)

    out: list[str] = []
    in_fence = False
    for line in lines:
        stripped = line.lstrip()
        if stripped.startswith("```") or stripped.startswith("~~~"):
            in_fence = not in_fence
            out.append(line)
            continue

        if not in_fence:
            # GitHub chapter files sit in docs/ru/ or docs/en/ and link ../images/...;
            # mkdocs-static-i18n resolves paths relative to docs_dir root.
            line = line.replace("](../images/", "](images/")
            line = line.replace('src="../images/', 'src="images/')
            line = line.replace("](../assets/", "](assets/")
            line = line.replace('src="../assets/', 'src="assets/')
            line = line.replace("](README.md)", "](index.md)")
            line = line.replace("](README.md#", "](index.md#")
            line = re.sub(r"\]\(\.\./en/([^)]+)\)", r"](../en/\1)", line)

        out.append(line)

    return "".join(out)


def on_page_markdown(markdown: str, page, config, files) -> str:
    src_path = getattr(page.file, "src_path", "").replace("\\", "/")

    # Strip GitHub-only top & bottom chapter breadcrumbs so MkDocs header/footer take over cleanly.
    markdown = _TOP_NAV_RE.sub("", markdown, count=1)
    markdown = _BOTTOM_NAV_RE.sub("", markdown)

    if src_path.startswith("ru/") or src_path.startswith("en/") or src_path in ("index.md",):
        markdown = _rewrite_paths_outside_fences(markdown)

    return markdown
