use crate::simd::testutil::{check_round_trips, check_stops_at_invalid};
use cpu_dispatch::tier::Ssse3;

#[test]
fn matches_reference() {
    let Some(ssse3) = Ssse3::get() else {
        return std::eprintln!("skipping: no SSSE3 on this machine");
    };
    check_round_trips(
        |t, i, o| super::encode(ssse3, t, i, o),
        |t, i, o| super::decode(ssse3, t, i, o),
    );
    check_stops_at_invalid(16, |t, i, o| super::decode(ssse3, t, i, o));
}
