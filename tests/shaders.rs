//! The browser draws with the same shaders as the window, translated from src/shader.wgsl into web/shaders.js.
//! After a change there: `WRITE=1 cargo test --test shaders`
#![cfg(not(target_env = "musl"))]

use naga::back::glsl::{Options, PipelineOptions, Version, Writer};
use naga::proc::BoundsCheckPolicies;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use std::collections::BTreeMap;

#[test]
fn the_shaders_of_the_browser_are_up_to_date() {
    let module = naga::front::wgsl::parse_str(include_str!("../src/shader.wgsl")).unwrap();
    let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module).unwrap();
    let options = Options { version: Version::Embedded { version: 300, is_webgl: true }, ..Options::default() };
    let mut out = String::from("// Made from src/shader.wgsl by tests/shaders.rs. Do not edit it.\nexport default {\n");
    for e in &module.entry_points {
        let pipe = PipelineOptions { shader_stage: e.stage, entry_point: e.name.clone(), multiview: None };
        let mut code = String::new();
        let policies = BoundsCheckPolicies::default();
        let names = Writer::new(&mut code, &module, &info, &options, &pipe, policies).unwrap().write().unwrap();
        // The place of each texture is its number in the source.
        let place = |t: naga::Handle<naga::GlobalVariable>| module.global_variables[t].binding.unwrap().binding;
        let textures: BTreeMap<_, _> = names.texture_mapping.iter().map(|(name, t)| (name, place(t.texture))).collect();
        let blocks: Vec<_> = names.uniforms.values().collect();
        let all = serde_json::json!({ "code": code, "textures": textures, "blocks": blocks });
        out += &format!("{}: {all},\n", e.name);
    }
    out += "};\n";
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/web/shaders.js");
    if std::env::var_os("WRITE").is_some() {
        std::fs::write(file, &out).unwrap();
    }
    assert!(std::fs::read_to_string(file).unwrap_or_default() == out, "run: WRITE=1 cargo test --test shaders");
}
