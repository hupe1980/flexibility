"""Compares a wheel rebuilt from the sdist with one built from the checkout: the same
description, licences and files, and no bytecode or stray extension in either or the sdist.

    python tools/python-dist-check.py SDIST WHEEL_FROM_SDIST WHEEL_FROM_CHECKOUT
"""

import sys
import tarfile
import zipfile

BUILT = (".pyc", ".so", ".pyd", ".dylib", ".dll")


def fail(message: str) -> None:
    sys.exit(f"python-dist-check: {message}")


def wheel(path: str) -> dict[str, bytes]:
    with zipfile.ZipFile(path) as z:
        return {n: z.read(n) for n in z.namelist() if not n.endswith(".dist-info/RECORD")}


sdist_path, rebuilt_path, direct_path = sys.argv[1:4]
with tarfile.open(sdist_path) as t:
    stray = [n for n in t.getnames() if n.endswith(BUILT) or "__pycache__" in n]
if stray:
    fail(f"the sdist holds built files: {stray}")

rebuilt, direct = wheel(rebuilt_path), wheel(direct_path)
if sorted(rebuilt) != sorted(direct):
    fail(f"different files: {sorted(set(rebuilt) ^ set(direct))}")
for name, data in direct.items():
    if name.endswith(("METADATA", ".txt")) or "/licenses/" in name:
        if rebuilt[name] != data:
            fail(f"{name} differs")
for path, files in ((rebuilt_path, rebuilt), (direct_path, direct)):
    extensions = [n for n in files if n.endswith(BUILT)]
    if len(extensions) != 1 or any("__pycache__" in n for n in files):
        fail(f"{path}: expected one extension and no bytecode, got {extensions}")
    if not any("/licenses/" in n for n in files):
        fail(f"{path}: no licence files")
print(f"python-dist-check: {len(direct)} files, description and licences identical")
