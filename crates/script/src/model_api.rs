// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `model.levels()` and `model.elements{cat, level, type}`: a script reads what the project
//! already holds and builds on it. Read only: a script still changes the model only through
//! the ops it emits.

use std::sync::Arc;

use mlua::{Lua, Table};

use crate::blocks::Opts;
use crate::values::{err, LResult, V3};
use crate::world::{World, WorldEl};

const CATS: &[&str] = &["wall", "slab", "column", "beam", "room", "component"];

/// What `model` reads in this run.
struct Held(Option<Arc<World>>);

fn world(lua: &Lua) -> LResult<Arc<World>> {
    match lua.app_data_ref::<Held>().and_then(|h| h.0.clone()) {
        Some(w) => Ok(w),
        None => err("model: this run has no project to read; run the script on a project, not on an empty start"),
    }
}

fn v3(p: [f64; 3]) -> V3 {
    V3::new(p[0], p[1], p[2])
}

fn row(lua: &Lua, e: &WorldEl) -> LResult<Table> {
    let t = lua.create_table()?;
    t.set("id", e.id)?;
    t.set("cat", e.cat)?;
    t.set("name", e.name.as_str())?;
    t.set("type", e.ty.as_str())?;
    t.set("level", e.level.as_str())?;
    t.set("from", v3(e.a))?;
    t.set("to", v3(e.b))?;
    t.set("length", v3(e.b).sub(v3(e.a)).len())?;
    t.set("height", e.height)?;
    t.set("thickness", e.thickness)?;
    if !e.outline.is_empty() {
        let o = lua.create_table()?;
        for (i, p) in e.outline.iter().enumerate() {
            o.set(i + 1, V3::new(p[0], p[1], e.a[2]))?;
        }
        t.set("outline", o)?;
    }
    Ok(t)
}

fn levels(lua: &Lua, _: ()) -> LResult<Table> {
    let w = world(lua)?;
    let out = lua.create_table()?;
    for (i, (n, z)) in w.levels.iter().enumerate() {
        let t = lua.create_table()?;
        t.set("name", n.as_str())?;
        t.set("elevation", *z)?;
        out.set(i + 1, t)?;
    }
    Ok(out)
}

fn elements(lua: &Lua, t: Option<Table>) -> LResult<Table> {
    let o = Opts::new("model.elements", t, lua)?;
    let cat = o.text("cat", "")?;
    let level = o.text("level", "")?;
    let ty = o.text("type", "")?;
    o.done()?;
    if !cat.is_empty() && !CATS.contains(&cat.as_str()) {
        return err(format!(
            "model.elements: cat `{cat}` is not one of {}",
            CATS.join(", ")
        ));
    }
    let w = world(lua)?;
    if !level.is_empty() && !w.levels.iter().any(|l| l.0 == level) {
        let names: Vec<&str> = w.levels.iter().map(|l| l.0.as_str()).collect();
        return err(format!(
            "model.elements: no level `{level}` (levels: {})",
            names.join(", ")
        ));
    }
    let out = lua.create_table()?;
    let mut n = 0;
    for e in &w.elements {
        if (!cat.is_empty() && e.cat != cat)
            || (!level.is_empty() && e.level != level)
            || (!ty.is_empty() && e.ty != ty)
        {
            continue;
        }
        n += 1;
        out.set(n, row(lua, e)?)?;
    }
    Ok(out)
}

pub(crate) fn install(lua: &Lua, w: Option<Arc<World>>) -> LResult<()> {
    lua.set_app_data(Held(w));
    let m = lua.create_table()?;
    m.set("levels", lua.create_function(levels)?)?;
    m.set("elements", lua.create_function(elements)?)?;
    lua.globals().set("model", m)?;
    Ok(())
}
