use crate::simd::Avx512Vbmi;
use crate::simd::testutil::{check_round_trips, check_stops_at_invalid};

#[test]
fn matches_reference() {
    let Some(vbmi) = Avx512Vbmi::get() else {
        return std::eprintln!("skipping: no AVX-512 VBMI on this machine");
    };
    check_round_trips(
        |t, i, o| super::encode(vbmi, t, i, o),
        |t, i, o| super::decode(vbmi, t, i, o),
    );
    check_stops_at_invalid(64, |t, i, o| super::decode(vbmi, t, i, o));
}
