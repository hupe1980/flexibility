//! 008: reading a received settlement back from its canonical text.

mod common;

use common::{berlin, day};
use flexibility::MeasurementPoint;
use flexibility::baseline::{self, Mbma};
use flexibility::jiff::civil::time;
use flexibility::{Deviation, Difference, Digest, Error, Power, Series, Settlement, kw, settle};

/// The evening of the README: mbma@1, ISPs 69–76, 3 kW ordered down; `actual71` in ISP 71.
fn evening(actual71: Power) -> Settlement {
    let grid = day();
    let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0)).unwrap();
    let measured = Series::new(
        grid.clone(),
        grid.numbers()
            .map(|isp| match isp {
                71 => actual71,
                69..=76 => kw!(4.5),
                _ => kw!(7),
            })
            .collect(),
    )
    .unwrap();
    let base = baseline::mbma(&measured, evening, Mbma { n: 4, gap: 1 }).unwrap();
    let actual = measured.over(evening).unwrap();
    let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(-3_000));
    settle(&base, &actual, &ordered, MeasurementPoint::ConnectionPoint).unwrap()
}

fn read(text: &str) -> Result<Settlement, Error> {
    Settlement::from_canonical(text, berlin())
}

fn path_of(err: &Error) -> &str {
    match err {
        Error::Receipt { path, .. } => path,
        other => panic!("not a receipt error: {other}"),
    }
}

#[test]
fn our_own_text_reads_back_equal() {
    let ours = evening(kw!(4.5));
    let text = ours.canonical();
    let theirs = read(&text).unwrap();
    assert_eq!(theirs, ours);
    assert_eq!(theirs.digest(), Digest::of(text.as_bytes()));
    assert_eq!(ours.diff(&theirs), None);
    assert_eq!(
        theirs.lines()[0].isp.to_string(),
        "ISP 69 (17:00–17:15 +01:00)"
    );
}

#[test]
fn a_received_settlement_diffs_to_the_first_disagreement() {
    let ours = evening(kw!(4.5));
    let theirs = read(&evening(kw!(4.4)).canonical()).unwrap();
    let d = ours.diff(&theirs).unwrap();
    assert!(matches!(
        d,
        Difference::Line {
            field: "actual",
            ours: 4_500,
            theirs: 4_400,
            ..
        }
    ));
    assert_eq!(
        d.to_string(),
        "ISP 71 (17:30–17:45 +01:00): actual ours 4.5 kW, theirs 4.4 kW"
    );
}

#[test]
fn a_text_that_is_not_exactly_canonical_is_refused() {
    let text = evening(kw!(4.5)).canonical();
    let spaced = text.replacen(',', ", ", 1);
    // The profile moved to the front: still the same members, no longer in canonical order.
    let reordered = format!(
        "{{\"profile\":\"flexibility.settlement@1\",{}",
        &text.replacen(",\"profile\":\"flexibility.settlement@1\"", "", 1)[1..]
    );
    let extra = text.replacen("{\"grid\"", "{\"a\":1,\"grid\"", 1);
    let duplicated = text.replacen(
        "\"profile\":\"flexibility.settlement@1\"",
        "\"profile\":\"flexibility.settlement@1\",\"profile\":\"flexibility.settlement@1\"",
        1,
    );
    for bad in [spaced, reordered, extra, duplicated] {
        let err = read(&bad).unwrap_err();
        assert!(matches!(err, Error::Receipt { .. }), "{err}");
        assert!(err.hint().is_some());
    }
}

#[test]
fn another_version_kind_or_method_is_refused_by_name() {
    let text = evening(kw!(4.5)).canonical();
    let cases = [
        (
            text.replace("flexibility.settlement@1", "flexibility.settlement@2"),
            "profile",
        ),
        (
            text.replace("flexibility.settlement@1", "flexibility.baseline@1"),
            "profile",
        ),
        (text.replace("mbma@1", "mbma@9"), "method"),
    ];
    for (bad, path) in cases {
        assert_eq!(path_of(&read(&bad).unwrap_err()), path);
    }
}

#[test]
fn a_line_or_total_that_breaks_the_rule_is_refused() {
    let ours = evening(kw!(4.5));
    let text = ours.canonical();
    // ISP 69: baseline 7 kW, actual 4.5 kW, ordered -3 kW → deficiency 500 W.
    let bad = text.replacen("\"deficiency\":500", "\"deficiency\":0", 1);
    let err = read(&bad).unwrap_err();
    assert_eq!(
        err.to_string(),
        "receipt at `lines[0].deficiency`: sent 0, the rule gives 500"
    );
    let total = ours.deficiency().watt_seconds();
    let bad = text.replace(&format!("\"deficiency_ws\":{total}"), "\"deficiency_ws\":1");
    assert_eq!(path_of(&read(&bad).unwrap_err()), "totals.deficiency_ws");
}

#[test]
fn isp_numbers_must_follow_the_grid() {
    let text = evening(kw!(4.5)).canonical();
    let bad = text.replacen("\"isp\":70", "\"isp\":71", 1);
    assert_eq!(path_of(&read(&bad).unwrap_err()), "lines[1].isp");
}

#[test]
fn untrusted_input_is_bounded() {
    let deep = "[".repeat(100_000);
    assert!(matches!(read(&deep), Err(Error::Receipt { .. })));
    let long = format!("{{\"canon\":{}}}", "9".repeat(1_000));
    assert!(
        read(&long)
            .unwrap_err()
            .to_string()
            .contains("integer too long")
    );
    let hostile = evening(kw!(4.5))
        .canonical()
        .replace("mbma@1", &format!("x\n{}", "y".repeat(500)));
    let msg = read(&hostile).unwrap_err().to_string();
    assert!(!msg.contains('\n') && msg.len() < 200, "{msg}");
    let _ = Power::ZERO;
}

#[test]
fn check_inputs_separates_commitments_from_source_evidence() {
    let local = evening(kw!(4.5));
    let raw = local.canonical();
    let expected = local.digest();
    let checks = read(&raw)
        .unwrap()
        .check_inputs(None, Some(expected))
        .unwrap();
    assert!(checks.actual && checks.ordered);
    assert_eq!(checks.baseline, None);
    assert_eq!(checks.receipt, Some(true));
    for (field, digest) in local
        .inputs()
        .iter()
        .copied()
        .chain([("baseline", local.baseline())])
    {
        let changed = raw.replace(&digest.to_string(), &Digest::of(b"substitute").to_string());
        let received = read(&changed).unwrap();
        let checks = received.check_inputs(None, Some(expected)).unwrap();
        assert_eq!(checks.actual, field != "actual");
        assert_eq!(checks.ordered, field != "ordered");
        assert_eq!(checks.receipt, Some(false));
        assert!(matches!(local.diff(&received),Some(Difference::Input{name,..}) if name==field));
    }
}

#[test]
fn local_baseline_checks_more_than_its_digest() {
    let measured = Series::filled(day(), kw!(7));
    let base = baseline::mbma(&measured, common::win(17, 0, 19, 0), Mbma { n: 4, gap: 1 }).unwrap();
    let local = evening(kw!(4.5));
    // Identical baseline watts, different source series.
    assert_eq!(
        local.check_inputs(Some(&base), None).unwrap().baseline,
        Some(false)
    );
    let changed = local
        .canonical()
        .replace(&local.baseline().to_string(), &base.digest().to_string());
    let received = read(&changed).unwrap();
    assert_eq!(
        received.check_inputs(Some(&base), None).unwrap().baseline,
        Some(true)
    );
    let other = read(&changed.replace("mbma@1", "schedule@1")).unwrap();
    assert_eq!(
        other.check_inputs(Some(&base), None).unwrap().baseline,
        Some(false)
    );
}

#[test]
#[cfg(unix)]
fn digest_script_hashes_all_bytes() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    for data in [b"x".as_slice(), b"x\n", b"x\n\n", b"x\0y"] {
        let mut child = Command::new("bash")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/digest.sh"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            Digest::of(data).to_string()
        );
    }
}
