"""S2 (EN 50491-12-2): PEBC power envelopes both ways, PPBC power sequences as schedules.

Messages are JSON text, UTF-8 bytes or mappings; ``power_envelope`` returns JSON text. S2 power
is consumption-positive, as here, so nothing is negated. A quantity is its S2 name, such as
``ELECTRIC.POWER.3_PHASE_SYMMETRIC``.
"""

from ._native import s2_limits as limits
from ._native import s2_power_envelope as power_envelope
from ._native import s2_schedule as schedule

__all__ = ["limits", "power_envelope", "schedule"]
