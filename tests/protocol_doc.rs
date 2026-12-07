//! The specification names the protocol version the crate speaks.

#[test]
fn the_specification_matches_the_protocol_version() {
    let heading = format!("**Protocol version {}**", brok_sdk::PROTOCOL_VERSION);
    assert!(include_str!("../docs/protocol.md").contains(&heading), "update docs/protocol.md");
}
