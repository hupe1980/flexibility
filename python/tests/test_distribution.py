"""SR-006: the sdist holds the package, its stubs, both licence texts and the crate's sources,
never a build product, cache or private file of the checkout. Wheels are compared with a
wheel rebuilt from the sdist in CI (tools/python-dist-check.py)."""

from __future__ import annotations

import shutil
import subprocess
import tarfile
from pathlib import Path

import pytest

PYTHON = Path(__file__).resolve().parents[1]
PACKAGE = {
    "__init__.py",
    "_case.py",
    "_frames.py",
    "_native.pyi",
    "accuracy.py",
    "baseline.py",
    "cli.py",
    "openadr.py",
    "pool.py",
    "py.typed",
    "s2.py",
    "uftp.py",
}
PRIVATE = ("concepts/", "specs/", ".specify/", ".claude/", "FEEDBACK_", "target/", ".env", ".git/")
BUILT = (".pyc", ".so", ".pyd", ".dylib", ".dll", "__pycache__")


@pytest.fixture(scope="module")
def sdist(tmp_path_factory: pytest.TempPathFactory) -> list[str]:
    maturin = shutil.which("maturin")
    if maturin is None:
        pytest.skip("maturin is not installed")
    out = tmp_path_factory.mktemp("sdist")
    subprocess.run([maturin, "sdist", "-o", str(out)], cwd=PYTHON, check=True, capture_output=True)
    [archive] = out.glob("*.tar.gz")
    with tarfile.open(archive) as t:
        root = t.getnames()[0].split("/")[0]
        return [n.removeprefix(root + "/") for n in t.getnames() if n != root]


def test_package_files_exactly(sdist: list[str]) -> None:
    shipped = {n.removeprefix("flexibility/") for n in sdist if n.startswith("flexibility/")}
    assert shipped == PACKAGE
    on_disk = {p.name for p in (PYTHON / "flexibility").iterdir() if not p.name.endswith(BUILT)}
    assert on_disk == PACKAGE, "a new file in python/flexibility: add it to PACKAGE"


def test_licences(sdist: list[str]) -> None:
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        assert f"licenses/{name}" in sdist
        assert (PYTHON / "licenses" / name).read_bytes() == (PYTHON.parent / name).read_bytes()


def test_nothing_private_or_built(sdist: list[str]) -> None:
    stray = [n for n in sdist if any(p in n for p in PRIVATE) or n.endswith(BUILT)]
    assert stray == []
