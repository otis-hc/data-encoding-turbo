use crate::simd::testutil::{check_round_trips, check_stops_at_invalid};
use cpu_dispatch::tier::Avx2;

#[test]
fn matches_reference() {
    let Some(avx2) = Avx2::get() else {
        return std::eprintln!("skipping: no AVX2 on this machine");
    };
    check_round_trips(
        |t, i, o| super::encode(avx2, t, i, o),
        |t, i, o| super::decode(avx2, t, i, o),
    );
    check_stops_at_invalid(32, |t, i, o| super::decode(avx2, t, i, o));
}
