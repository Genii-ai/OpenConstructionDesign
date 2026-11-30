// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A script reads the walls, levels and rooms the project already holds.

use ddc_model::{LayerSpec, Model, WallSpec};
use ddc_ops::{Cat, Ref};
use ddc_script::{GeoScript, RunOpts, Sandbox, World};
use serde_json::json;

fn project() -> Model {
    let mut m = Model::open(":memory:").unwrap();
    let l0 = m.add_level("L0", 0.0).unwrap();
    m.add_level("L1", 3.0).unwrap();
    let wt = m
        .add_wall_type(
            "W200",
            &[LayerSpec {
                material: "masonry".into(),
                thickness: 0.2,
            }],
        )
        .unwrap();
    for (a, b) in [((0.0, 0.0), (5.0, 0.0)), ((5.0, 0.0), (5.0, 4.0))] {
        m.add_wall(&WallSpec {
            a,
            b,
            level: l0,
            base_offset: 0.0,
            height: 3.0,
            wall_type: wt,
            offset0: None,
        })
        .unwrap();
    }
    m
}

fn run(src: &str, m: Option<&Model>) -> Result<ddc_script::ScriptRun, ddc_script::ScriptError> {
    let mut o = RunOpts::new(Ref::name(Cat::Level, "L0"), json!({}));
    if let Some(m) = m {
        o.world = World::for_script(src, m).unwrap();
    }
    Sandbox.run(src, &o)
}

#[test]
fn a_script_reads_levels_and_walls_of_the_project() {
    let m = project();
    let r = run(
        r#"
local lv = model.levels()
assert(#lv == 2 and lv[2].name == "L1" and lv[2].elevation == 3, "levels")
local ws = model.elements{cat = "wall"}
assert(#ws == 2, "walls " .. #ws)
assert(ws[1].type == "W200" and math.abs(ws[1].length - 5) < 1e-9, "length")
assert(math.abs(ws[1].thickness - 0.2) < 1e-9 and ws[1].height == 3, "section")
assert(#model.elements{cat = "wall", level = "L1"} == 0, "level filter")
-- build on what is there: a column at the end of every wall
for _, w in ipairs(ws) do
  member{from = w.to, to = w.to + vec3(0, 0, w.height), profile = profile.rect(0.2, 0.2)}
end
"#,
        Some(&m),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.parts.len(), 2);
}

#[test]
fn model_without_a_project_and_bad_options_say_what_to_change() {
    let e = run("local x = model.levels()", None).unwrap_err();
    assert!(e.message.contains("no project to read"), "{e}");
    let m = project();
    let e = run("model.elements{cat = \"wal\"}", Some(&m)).unwrap_err();
    assert!(e.message.contains("is not one of wall"), "{e}");
    let e = run("model.elements{level = \"L9\"}", Some(&m)).unwrap_err();
    assert!(e.message.contains("levels: L0, L1"), "{e}");
}
