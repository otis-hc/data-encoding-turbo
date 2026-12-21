use crate::simd::testutil::{check_round_trips, check_stops_at_invalid};

#[test]
fn matches_reference() {
    check_round_trips(
        |t, i, o| super::encode(t, i, o),
        |t, i, o| super::decode(t, i, o),
    );
    check_stops_at_invalid(16, |t, i, o| super::decode(t, i, o));
}
