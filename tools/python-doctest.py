"""Runs every Python example of the site's Python page and the READMEs, and the docstring
examples of the package. The examples of one page share a namespace, in order, as a reader
running them one after the other would."""

import doctest
import re
import sys
from pathlib import Path

import flexibility

ROOT = Path(__file__).resolve().parents[1]
PAGES = [ROOT / "site/content/docs/python.md", ROOT / "python/README.md", ROOT / "README.md"]
BLOCK = re.compile(r"^```python\n(.*?)^```", re.S | re.M)

count = 0
for page in PAGES:
    namespace: dict[str, object] = {}
    for i, code in enumerate(BLOCK.findall(page.read_text()), start=1):
        try:
            exec(compile(code, f"{page.relative_to(ROOT)} example {i}", "exec"), namespace)
        except Exception as e:
            sys.exit(f"{page.relative_to(ROOT)} example {i}: {type(e).__name__}: {e}")
        count += 1
failed, tried = doctest.testmod(flexibility)
if failed:
    sys.exit(f"{failed} of {tried} docstring examples failed")
print(f"{count} Python examples and {tried} docstring examples ran")
