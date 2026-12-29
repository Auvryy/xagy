"""Compare Google's published agy settings and commands with the ones xagy knows.

Prints a Markdown report, or nothing if there is nothing new.
"""

import html
import json
import re
import sys
import urllib.request

SCHEMA = "https://antigravity.google/schemas/v1/settings.json"
DOCS = "https://antigravity.google/docs/cli/reference"


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.read().decode()


def settings(schema):
    return schema.get("properties", {})


ours = settings(json.load(open("assets/agy-settings.json")))
theirs = settings(json.loads(get(SCHEMA)))
if not theirs:
    sys.exit("The settings schema has a new format")

# Handled elsewhere in xagy, or used by agy but missing from its schema
ignored = {"$schema", "model", "showThinking", "trustedWorkspaces"}
ours = {k: v for k, v in ours.items() if k not in ignored}
theirs = {k: v for k, v in theirs.items() if k not in ignored}

lines = []
# Objects are edited in settings.json and not listed in xagy
tracked = {
    k
    for k, v in theirs.items()
    if v.get("type") in ("string", "boolean", "integer", "number", "array")
}
for key in sorted(tracked - set(ours)):
    lines.append(f"- New setting `{key}`: {theirs[key].get('description', '')}")
for key in sorted(set(ours) - set(theirs)):
    lines.append(f"- Setting `{key}` is gone")
for key in sorted(set(ours) & set(theirs)):
    their_enum = theirs[key].get("enum") or []
    our_enum = ours[key].get("enum") or []
    new = set(their_enum) - set(our_enum)
    if new:
        lines.append(f"- Setting `{key}` has new values: {sorted(new)}")
    their_items = theirs[key].get("items")
    our_items = ours[key].get("items")
    their_item_enum = (their_items.get("enum") or []) if isinstance(their_items, dict) else []
    our_item_enum = (our_items.get("enum") or []) if isinstance(our_items, dict) else []
    item_new = set(their_item_enum) - set(our_item_enum)
    if item_new:
        lines.append(f"- Setting `{key}` has new item values: {sorted(item_new)}")

source = open("src/app/commands.rs").read()
known = set(re.findall(r'"([a-z][a-z-]+)"', source))
known |= set(open(".github/agy-commands.txt").read().split())
page = html.unescape(get(DOCS))
commands = set(re.findall(r"<code[^>]*>\s*/([a-z]+(?:-[a-z]+)*)(?![-\w])", page))
if not commands:
    sys.exit("The command reference has a new format")
for name in sorted(commands - known):
    lines.append(f"- New command `/{name}`")

if lines:
    print(f"Compared with {SCHEMA} and {DOCS}.\n")
    print("\n".join(lines))
    print("\nUpdate `assets/agy-settings.json`, `src/app/commands.rs` and `docs/agy-features.md`.")
