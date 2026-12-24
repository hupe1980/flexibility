"""User story 5: protocol documents. The crate's `curtail_pv` example and converter tests,
ported: OpenADR 3 and S2 JSON in, limits and schedules out, JSON back."""

from __future__ import annotations

import json
from typing import Any

import pytest

import flexibility as fx
from flexibility import openadr, s2

NOON_CAP = {
    "id": "noon-cap",
    "programID": "solar-peak",
    "createdDateTime": "2026-06-01T06:00:00Z",
    "modificationDateTime": "2026-06-01T06:00:00Z",
    "payloadDescriptors": [{"payloadType": "EXPORT_CAPACITY_LIMIT", "units": "KW"}],
    "intervalPeriod": {"start": "2026-06-01T10:30:00Z", "duration": "PT1H"},
    "intervals": [{"id": 0, "payloads": [{"type": "EXPORT_CAPACITY_LIMIT", "values": [4]}]}],
}

PV_INSTRUCTION = """{
  "message_type": "PEBC.Instruction",
  "message_id": "xxx",
  "id": "envelope1",
  "execution_time": "2024-08-24T15:00:00Z",
  "abnormal_condition": false,
  "power_constraints_id": "powerConstraint1",
  "power_envelopes": [
    {
      "id": "pe_xxx",
      "commodity_quantity": "ELECTRIC.POWER.L1",
      "power_envelope_elements": [
        { "duration": 3600000, "upper_limit": 0, "lower_limit": -2000.0 }
      ]
    }
  ]
}"""

L1 = "ELECTRIC.POWER.L1"
SYMMETRIC = "ELECTRIC.POWER.3_PHASE_SYMMETRIC"


@pytest.fixture
def noon() -> fx.Grid:
    return fx.Grid("2026-06-01T10:00:00Z", 8, isp_minutes=15, zone="Europe/Berlin")


def test_curtail_pv(noon: fx.Grid) -> None:
    window = fx.Window(noon.start, noon.end)
    vtn = fx.Provenance("vtn.example", "noon-cap", noon.start)
    caps = openadr.limits(NOON_CAP, window=window, received=noon.start, provenance=vtn)
    assert len(caps) == 1
    array = fx.Provenance("site.example", "pv-10kWp", noon.start)
    envelope = fx.Envelope.unbounded(noon).apply_all(
        [fx.Limit.band(window, fx.kw(-10), fx.w(0), array), *caps]
    )
    first = [str(envelope.explain(isp)).splitlines()[0] for isp in noon.numbers]
    assert first[2] == (
        "ISP 3 (12:30–12:45 +02:00): min -4 kW (vtn.example noon-cap), "
        "max 0 W (site.example pv-10kWp)"
    )

    pe = json.loads(s2.power_envelope(envelope, id="pe-noon", quantity=SYMMETRIC))
    elements = [
        (e["duration"] // 60_000, e["lower_limit"], e["upper_limit"])
        for e in pe["power_envelope_elements"]
    ]
    assert elements == [(30, -10000.0, 0.0), (60, -4000.0, 0.0), (30, -10000.0, 0.0)]


@pytest.mark.parametrize("form", ["mapping", "text", "bytes"])
def test_document_forms_agree(noon: fx.Grid, form: str) -> None:
    doc: Any = {
        "mapping": NOON_CAP,
        "text": json.dumps(NOON_CAP),
        "bytes": json.dumps(NOON_CAP).encode(),
    }[form]
    window = fx.Window(noon.start, noon.end)
    vtn = fx.Provenance("vtn.example", "noon-cap", noon.start)
    [cap] = openadr.limits(doc, window=window, received=noon.start, provenance=vtn)
    assert cap.bounds == fx.Bounds.at_least(fx.kw(-4))


def test_openadr_round_trip(noon: fx.Grid) -> None:
    window = fx.Window(noon.start, noon.end)
    vtn = fx.Provenance("vtn.example", "noon-cap", noon.start)
    caps = openadr.limits(NOON_CAP, window=window, received=noon.start, provenance=vtn)
    sent = json.loads(openadr.event("solar-peak", caps))
    assert sent["programID"] == "solar-peak"
    back = openadr.limits(sent, window=window, received=noon.start, provenance=vtn)
    assert [(c.window, c.bounds) for c in back] == [(c.window, c.bounds) for c in caps]


def test_openadr_usage() -> None:
    hours = fx.Grid("2026-03-14T00:00:00Z", 2, isp_minutes=60, zone="UTC")
    event = {
        "id": "e1",
        "programID": "p1",
        "createdDateTime": "2026-03-13T12:00:00Z",
        "modificationDateTime": "2026-03-13T12:00:00Z",
        "payloadDescriptors": [{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}],
        "intervalPeriod": {"start": "2026-03-14T00:00:00Z", "duration": "PT1H"},
        "intervals": [
            {"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [7.56]}]},
            {"id": 1, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}]},
        ],
    }
    report = {
        "id": "r1",
        "eventID": "e1",
        "clientID": "ven-client-1",
        "clientName": "ven-1",
        "createdDateTime": "2026-03-14T02:00:00Z",
        "modificationDateTime": "2026-03-14T02:00:00Z",
        "payloadDescriptors": [{"payloadType": "USAGE", "units": "KWH"}],
        "resources": [
            {
                "resourceName": "meter-1",
                "intervals": [
                    {"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]},
                    {"id": 1, "payloads": [{"type": "USAGE", "values": [4.2]}]},
                ],
            }
        ],
    }
    power = openadr.usage(report, resource="meter-1", grid=hours, rounding="exact", event=event)
    assert power.values == [fx.kw(3), fx.kw(4.2)]


def test_s2_limits() -> None:
    cem = fx.Provenance("ems.example", "envelope1", "2024-08-24T12:00:00Z")
    [limit] = s2.limits(PV_INSTRUCTION, quantity=L1, provenance=cem)
    assert limit.bounds == fx.Bounds(fx.kw(-2), fx.w(0))
    assert limit.window == fx.Window("2024-08-24T15:00:00Z", "2024-08-24T16:00:00Z")


def test_s2_message_type_checked() -> None:
    cem = fx.Provenance("ems.example", "envelope1", "2024-08-24T12:00:00Z")
    wrong = PV_INSTRUCTION.replace("PEBC.Instruction", "PPBC.PowerSequence")
    with pytest.raises(fx.Error, match="message_type") as refused:
        s2.limits(wrong, quantity=L1, provenance=cem)
    assert refused.value.kind == "json"


def sequence(elements: list[tuple[int, float]]) -> dict[str, Any]:
    return {
        "id": "seq-1",
        "elements": [
            {
                "duration": secs * 1000,
                "power_values": [{"value_expected": watts, "commodity_quantity": L1}],
            }
            for secs, watts in elements
        ],
        "is_interruptible": False,
        "max_pause_before": None,
        "abnormal_condition_only": False,
    }


def test_s2_schedule(day: fx.Grid) -> None:
    cem = fx.Provenance("ems.example", "seq-1", day.local("12:00"))
    seq = sequence([(1800, 2000.0), (900, 1500.5)])
    start = day.local("17:00")
    with pytest.raises(fx.Error, match=r"1500\.5"):
        s2.schedule(seq, read=L1, start=start, grid=day, rounding="exact", provenance=cem)
    plan = s2.schedule(
        seq, read=L1, start=start, grid=day, rounding="half_away_from_zero", provenance=cem
    )
    assert plan.series.grid.first == 69
    assert plan.series.watts == [2000, 2000, 1501]


@pytest.mark.parametrize(
    "document",
    ["", "{", "[]", '{"id": 1}', b"\xff\xfe", "x" * 10_000, "[" * 1000 + "]" * 1000],
)
def test_invalid_documents_refused(document: str | bytes) -> None:
    cem = fx.Provenance("ems.example", "x", "2024-08-24T12:00:00Z")
    with pytest.raises(fx.Error) as refused:
        s2.limits(document, quantity=L1, provenance=cem)
    assert refused.value.kind == "json"


def test_unknown_quantity_refused() -> None:
    cem = fx.Provenance("ems.example", "x", "2024-08-24T12:00:00Z")
    with pytest.raises(fx.Error) as refused:
        s2.limits(PV_INSTRUCTION, quantity="ELECTRIC.POWER.L4", provenance=cem)
    assert refused.value.kind == "quantity"
