//! Did a heat pump keep the grid operator's § 14a limits? The delivery evidence a control box
//! exported (CLS.EEDI) says which caps the equipment held and when; one-minute power says what
//! it drew. VDE FNN asks an operator to keep both for two years (recommendation on BK6-22-300,
//! Tenorziffer 2b, § 2.2). Run with `cargo run --features cls --example prove_a_limit`.

use flexibility::cls::{
    self,
    wire::engine::{Evidence, Stamp},
};
use flexibility::jiff::civil::{date, time};
use flexibility::jiff::tz::TimeZone;
use flexibility::{Grid, IspDuration, Series, kw};

/// 17:05: 4.2 kW for two hours. 17:20: 3 kW,
/// refused by the heat pump. 17:35: loosened to 6 kW. 18:00: released.
const EVIDENCE: &str = r#"[
  {"path": "controlBox", "route": "site-7/heat-pump", "sequence": 1, "requestId": "b1-cap",
   "received": {"at": 1796141100, "run": 1, "tick": 300},
   "dispatched": {"at": 1796141101, "run": 1, "tick": 301}, "completed": {"at": 1796141102, "run": 1, "tick": 302}, "errorNumber": 0,
   "limits": {"consumption": {"value": 4200, "active": true, "duration": 7200}}},
  {"path": "controlBox", "route": "site-7/heat-pump", "sequence": 2, "requestId": "3f-refused",
   "received": {"at": 1796142000, "run": 1, "tick": 1200},
   "dispatched": {"at": 1796142000, "run": 1, "tick": 1200}, "completed": {"at": 1796142001, "run": 1, "tick": 1201}, "errorNumber": 3,
   "limits": {"consumption": {"value": 3000, "active": true}}},
  {"path": "controlBox", "route": "site-7/heat-pump", "sequence": 3, "requestId": "c9-looser",
   "received": {"at": 1796142900, "run": 1, "tick": 2100},
   "dispatched": {"at": 1796142900, "run": 1, "tick": 2100}, "completed": {"at": 1796142902, "run": 1, "tick": 2102}, "errorNumber": 0,
   "limits": {"consumption": {"value": 6000, "active": true}}},
  {"path": "controlBox", "route": "site-7/heat-pump", "sequence": 4, "requestId": "7a-release",
   "received": {"at": 1796144400, "run": 1, "tick": 3600},
   "dispatched": {"at": 1796144400, "run": 1, "tick": 3600}, "completed": {"at": 1796144401, "run": 1, "tick": 3601}, "errorNumber": 0,
   "limits": {"consumption": {"value": 0, "active": false}}}
]"#;

/// `LocalDevice::stamp` at the export, 22:00: it shows that the clock was not corrected in between.
const EXPORTED: Stamp = Stamp {
    at: 1_796_158_800,
    run: 1,
    tick: 18_000,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let berlin = TimeZone::get("Europe/Berlin")?;
    let day = Grid::day(date(2026, 12, 1), &berlin, IspDuration::from_minutes(1)?)?;
    let evening = day.window(time(17, 0, 0, 0), time(18, 15, 0, 0))?;

    let records: Vec<Evidence> = serde_json::from_str(EVIDENCE)?;
    let caps = cls::in_force(&records, EXPORTED, evening.until(), "dso.example")?;
    assert_eq!(caps.len(), 2);

    // The heat pump's power per minute: 9 kW, 4.1 kW once capped, 5.8 kW once loosened, 9 kW again
    // after the release. At 17:30 it slips to 4.5 kW for a minute.
    let measured = Series::filled(day, kw!(0)).over(evening)?;
    let grid = measured.grid().clone();
    let first = grid.first();
    let values = grid.numbers().map(|isp| match isp - first {
        0..=5 | 61.. => kw!(9),
        30 => kw!(4.5),
        6..=35 => kw!(4.1),
        _ => kw!(5.8),
    });
    let measured = Series::new(grid.clone(), values.collect())?;

    for cap in &caps {
        let adherence = cap.check(&measured)?;
        let label = |isp| grid.label(isp).map(|l| l.to_string()).unwrap_or_default();
        println!("{} by {}", cap.bounds(), cap.provenance());
        println!("  judged {}", label(*adherence.judged.start()));
        println!("      to {}", label(*adherence.judged.end()));
        println!("  kept: {}", adherence.kept());
        for violation in &adherence.violations {
            println!("  {violation}");
        }
    }

    let broken: Vec<_> = caps
        .iter()
        .map(|cap| Ok(cap.check(&measured)?.violations.len()))
        .collect::<Result<_, flexibility::Error>>()?;
    assert_eq!(broken, [1, 0]);
    Ok(())
}
