"""Baselines: what a site would have drawn anyway.

Each method has an id that never changes its meaning (``mbma@1``), required parameters (none
has a default) and a card: formula, rounding, what it suits and how it can be gamed.
"""

from ._native import (
    METHODS,
    Adjustment,
    Baseline,
    Derivation,
    MethodCard,
    card,
    cards,
    dprognosis,
    mbma,
    schedule,
    xofy,
)

__all__ = [
    "METHODS",
    "Adjustment",
    "Baseline",
    "Derivation",
    "MethodCard",
    "card",
    "cards",
    "dprognosis",
    "mbma",
    "schedule",
    "xofy",
]
