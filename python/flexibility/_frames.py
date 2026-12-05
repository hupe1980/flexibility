"""numpy, pandas and Polars forms of series and results; each library is imported only here,
when asked for, so the package needs none of them."""

from __future__ import annotations

import datetime as dt
from collections.abc import Mapping, Sequence
from typing import Any


def array(watts: Sequence[int]) -> Any:
    import numpy as np

    return np.asarray(watts, dtype=np.int64)


def _index(starts_us: Sequence[int], zone: str | dt.tzinfo) -> Any:
    import pandas as pd

    utc = pd.to_datetime(list(starts_us), unit="us", utc=True)
    return pd.DatetimeIndex(utc).tz_convert(zone).rename("start")


def _column(values: Sequence[Any]) -> Any:
    import pandas as pd

    if any(v is None for v in values) and all(v is None or isinstance(v, int) for v in values):
        return pd.array(list(values), dtype="Int64")
    return list(values)


def series(
    starts_us: Sequence[int], zone: str | dt.tzinfo, watts: Sequence[int], first: int, flavor: str
) -> Any:
    if flavor == "polars":
        isps = list(range(first, first + len(watts)))
        return frame(starts_us, zone, {"isp": isps, "watts": watts}, "polars")
    import pandas as pd

    return pd.Series(list(watts), index=_index(starts_us, zone), name="watts", dtype="int64")


def frame(
    starts_us: Sequence[int],
    zone: str | dt.tzinfo,
    columns: Mapping[str, Sequence[Any]],
    flavor: str,
) -> Any:
    if flavor == "polars":
        import polars as pl

        # Polars names zones by IANA name only; a fixed offset stays UTC.
        start = pl.Series("start", list(starts_us), dtype=pl.Int64).cast(pl.Datetime("us", "UTC"))
        if isinstance(zone, str):
            start = start.dt.convert_time_zone(zone)
        data: dict[str, Any] = {"start": start}
        for key, values in columns.items():
            ints = all(v is None or isinstance(v, int) for v in values)
            data[key] = pl.Series(key, list(values), dtype=pl.Int64 if ints else pl.String)
        return pl.DataFrame(data)
    import pandas as pd

    return pd.DataFrame(
        {key: _column(values) for key, values in columns.items()}, index=_index(starts_us, zone)
    )
