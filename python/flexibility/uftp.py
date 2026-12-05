"""UFTP 3.1 (Shapeshifter) messages as plain XML, ``str`` or ``bytes``.

Read with the ``uftp`` crate's own decoder: its size limits, the XSD and the specification's
rules, and no signature. Pass only XML you already trust: an archive, or a message a verified
transport delivered. A FlexRequest is a deviation envelope, a FlexOffer option an offer to
check against it, a FlexOrder the ordered deviation to settle, and a FlexSettlement's items
are checked on their own or against your settlement.

DeliveredFlexPower and PowerDeficiency are unsigned by the specification: ``sign`` names the
contract's reading, ``"magnitude"`` or ``"as_ordered"``, with no default.
"""

from ._native import Discrepancy
from ._native import uftp_check as check
from ._native import uftp_compare as compare
from ._native import uftp_offer as offer
from ._native import uftp_ordered as ordered
from ._native import uftp_request as request

__all__ = ["Discrepancy", "check", "compare", "offer", "ordered", "request"]
