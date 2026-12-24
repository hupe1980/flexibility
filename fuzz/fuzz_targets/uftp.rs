//! A UFTP request, offer, order or settlement, once its signature is verified. Every power
//! stands at the ISPs its element names and at no other, and an order never exceeds the offer.
#![no_main]

use flexibility::Rounding;
use flexibility::uftp::{
    self, FlexSign,
    wire::{DecodeOptions, IspSpan, Message},
};
use flexibility_fuzz::{another_number, read};
use libfuzzer_sys::{fuzz_mutator, fuzz_target};

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    another_number(data, size, max_size, seed)
});

fuzz_target!(|xml: &[u8]| {
    match read(Message::decode_unverified(xml, DecodeOptions::default())) {
        Some(Message::FlexRequest(request)) => {
            if let Some(envelope) = read(uftp::request(&request)) {
                assert_eq!(envelope.grid(), &uftp::grid(&request.header).unwrap());
                for isp in envelope.grid().numbers() {
                    let named = request.isps.iter().find(|e| covers(e.span, isp));
                    let written = named.map(|e| (e.min_power, e.max_power));
                    let read = envelope.band(isp);
                    assert_eq!(read.map(|b| (b.min.watts(), b.max.watts())), written);
                }
            }
        }
        Some(Message::FlexOffer(offer)) => {
            for option in &offer.options {
                if let Some(profile) = read(uftp::profile(&offer.header, &option.isps)) {
                    for (isp, read) in profile.grid().numbers().zip(profile.values()) {
                        let named = option.isps.iter().find(|e| covers(e.span, isp));
                        assert_eq!(read.map(|d| d.watts()), named.map(|e| e.power));
                    }
                }
            }
        }
        Some(Message::FlexOrder(order)) => {
            if let Some(ordered) = read(uftp::ordered(&order, Rounding::TowardZero)) {
                for (isp, read) in ordered.grid().numbers().zip(ordered.values()) {
                    let named = order.isps.iter().find(|e| covers(e.span, isp));
                    let offered = named.map_or(0, |e| e.power);
                    assert!(read.watts().unsigned_abs() <= offered.unsigned_abs());
                    assert!(read.watts() == 0 || read.watts().signum() == offered.signum());
                }
            }
        }
        Some(Message::FlexSettlement(settlement)) => {
            for order in &settlement.order_settlements {
                for sign in [FlexSign::AsOrdered, FlexSign::Magnitude] {
                    let Some(found) = read(uftp::check(order, sign)) else {
                        continue;
                    };
                    for d in found {
                        assert!(order.isps.iter().any(|e| covers(e.span, d.isp)));
                    }
                }
            }
        }
        _ => {}
    }
});

fn covers(span: IspSpan, isp: u32) -> bool {
    (span.start()..=span.end()).contains(&isp)
}
