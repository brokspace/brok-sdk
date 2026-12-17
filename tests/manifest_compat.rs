//! Compatibility of `shard.json`: the manifests of the organization's shards
//! (copied from their repositories into `tests/fixtures/manifests`) still parse,
//! validate, and are written exactly as the previous release wrote them
//! (`*.written` files, produced by brok-sdk 0.7.0).

use std::fs;
use std::path::Path;

use brok_sdk::manifest::ShardManifest;

#[test]
fn existing_manifests_parse_and_serialize_unchanged() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/manifests");
    let mut checked = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let json = fs::read_to_string(&path).unwrap();
        let manifest = ShardManifest::from_json(&json).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(manifest.contexts.is_empty());
        let expected = fs::read_to_string(path.with_extension("written")).unwrap();
        assert_eq!(manifest.to_json_pretty(), expected.trim_end(), "{} is written differently", path.display());
        checked += 1;
    }
    assert!(checked >= 6, "only {checked} manifests found");
}

#[test]
fn a_contexts_shard_parses() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/contexts-brok-pocket.json");
    let manifest = ShardManifest::from_json(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(manifest.contexts, ["contexts"]);
    assert_eq!(manifest.skills, ["skills"]);
}
