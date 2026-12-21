use crate::simd::testutil::{check_round_trips, check_stops_at_invalid};
use cpu_dispatch::tier::Neon;

#[test]
fn matches_reference() {
    let Some(neon) = Neon::get() else {
        return std::eprintln!("skipping: no NEON on this machine");
    };
    check_round_trips(
        |t, i, o| super::encode(neon, t, i, o),
        |t, i, o| super::decode(neon, t, i, o),
    );
    check_stops_at_invalid(16, |t, i, o| super::decode(neon, t, i, o));
}
