// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A read-only copy of what the project already holds, taken before the script runs. The script
//! asks it through `model.levels()` and `model.elements{...}`; nothing in it can be changed
//! from Lua, so the sandbox rules and the one-envelope output stay as they are.

use std::collections::HashMap;

use ddc_model::Model;

/// One existing element as a script sees it. Lengths in metres, z absolute.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldEl {
    /// `wall`, `slab`, `column`, `beam`, `room` or `component`.
    pub cat: &'static str,
    pub id: i64,
    pub level: String,
    /// Type name (wall, slab, member and component types).
    pub ty: String,
    pub name: String,
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub height: f64,
    /// Sum of the layers of a wall or slab; 0 where the element has none.
    pub thickness: f64,
    /// Outer ring of a slab in plan.
    pub outline: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    /// Name and elevation of every level, lowest first.
    pub levels: Vec<(String, f64)>,
    pub elements: Vec<WorldEl>,
}

fn s<E: ToString>(x: E) -> String {
    x.to_string()
}

/// Rows of one query, each mapped by `f`.
fn rows<T>(
    m: &Model,
    sql: &str,
    args: &[i64],
    f: impl FnMut(&rusqlite::Row<'_>) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let mut st = m.sql().prepare(sql).map_err(s)?;
    let mut f = f;
    let mut q = st.query(rusqlite::params_from_iter(args)).map_err(s)?;
    let mut out = vec![];
    while let Some(r) = q.next().map_err(s)? {
        out.push(f(r)?);
    }
    Ok(out)
}

impl World {
    /// The copy for one run, taken only when the script text mentions `model`: a big project is
    /// not read for a script that never looks at it.
    pub fn for_script(src: &str, m: &Model) -> Result<Option<std::sync::Arc<World>>, String> {
        if !src.contains("model") {
            return Ok(None);
        }
        World::read(m).map(|w| Some(std::sync::Arc::new(w)))
    }

    /// Reads the committed model. A table that cannot be read is an error, not an empty list.
    pub fn read(m: &Model) -> Result<World, String> {
        let mut w = World::default();
        let mut elev = HashMap::new();
        let mut lname = HashMap::new();
        for (id, n, z) in rows(
            m,
            "SELECT id,name,elevation FROM level ORDER BY elevation,id",
            &[],
            |r| {
                Ok((
                    r.get::<_, i64>(0).map_err(s)?,
                    r.get::<_, String>(1).map_err(s)?,
                    r.get::<_, f64>(2).map_err(s)?,
                ))
            },
        )? {
            elev.insert(id, z);
            lname.insert(id, n.clone());
            w.levels.push((n, z));
        }
        let z0 = |l: i64| elev.get(&l).copied().unwrap_or(0.0);
        let ln = |l: i64| lname.get(&l).cloned().unwrap_or_default();
        let el = |cat, id, l, ty: Option<String>, a, b| {
            let ty = ty.unwrap_or_default();
            WorldEl {
                cat,
                id,
                level: ln(l),
                name: ty.clone(),
                ty,
                a,
                b,
                height: 0.0,
                thickness: 0.0,
                outline: vec![],
            }
        };
        let f = |r: &rusqlite::Row<'_>, i: usize| r.get::<_, f64>(i).map_err(s);
        let n = |r: &rusqlite::Row<'_>, i: usize| r.get::<_, i64>(i).map_err(s);
        let t = |r: &rusqlite::Row<'_>, i: usize| r.get::<_, Option<String>>(i).map_err(s);

        let walls = rows(
            m,
            "SELECT w.id,w.level,t.name,w.ax,w.ay,w.bx,w.by,w.base_offset,w.height,\
             COALESCE((SELECT SUM(thickness) FROM wall_type_layer WHERE wtype=w.wtype),0) \
             FROM wall w LEFT JOIN wall_type t ON t.id=w.wtype ORDER BY w.id",
            &[],
            |r| {
                Ok((
                    n(r, 0)?,
                    n(r, 1)?,
                    t(r, 2)?,
                    [f(r, 3)?, f(r, 4)?, f(r, 5)?, f(r, 6)?],
                    f(r, 7)?,
                    f(r, 8)?,
                    f(r, 9)?,
                ))
            },
        )?;
        for (id, l, ty, p, off, height, thickness) in walls {
            let z = z0(l) + off;
            let mut e = el("wall", id, l, ty, [p[0], p[1], z], [p[2], p[3], z]);
            e.height = height;
            e.thickness = thickness;
            w.elements.push(e);
        }

        let slabs = rows(
            m,
            "SELECT s.id,s.level,t.name,s.offset,\
             COALESCE((SELECT SUM(thickness) FROM slab_type_layer WHERE stype=s.stype),0) \
             FROM slab s LEFT JOIN slab_type t ON t.id=s.stype ORDER BY s.id",
            &[],
            |r| Ok((n(r, 0)?, n(r, 1)?, t(r, 2)?, f(r, 3)?, f(r, 4)?)),
        )?;
        for (id, l, ty, off, thickness) in slabs {
            let outline = rows(
                m,
                "SELECT x,y FROM slab_vertex WHERE slab=?1 AND ring=0 ORDER BY idx",
                &[id],
                |r| Ok([f(r, 0)?, f(r, 1)?]),
            )?;
            let z = z0(l) + off;
            let p = outline.first().copied().unwrap_or([0.0, 0.0]);
            let mut e = el("slab", id, l, ty, [p[0], p[1], z], [p[0], p[1], z]);
            e.thickness = thickness;
            e.outline = outline;
            w.elements.push(e);
        }

        let cols = rows(
            m,
            "SELECT c.id,c.level,t.name,c.x,c.y,c.base_offset,c.top_offset,c.top_level \
             FROM col c LEFT JOIN member_type t ON t.id=c.mtype ORDER BY c.id",
            &[],
            |r| {
                Ok((
                    n(r, 0)?,
                    n(r, 1)?,
                    t(r, 2)?,
                    f(r, 3)?,
                    f(r, 4)?,
                    f(r, 5)?,
                    f(r, 6)?,
                    r.get::<_, Option<i64>>(7).map_err(s)?,
                ))
            },
        )?;
        for (id, l, ty, x, y, bo, to, top) in cols {
            let base = z0(l) + bo;
            // a column without a top level runs to the next level up
            let top_z = match top {
                Some(t) => z0(t) + to,
                None => {
                    let up = w
                        .levels
                        .iter()
                        .map(|v| v.1)
                        .filter(|z| *z > z0(l) + 1e-9)
                        .fold(f64::INFINITY, f64::min);
                    if up.is_finite() {
                        up + to
                    } else {
                        base
                    }
                }
            };
            let mut e = el("column", id, l, ty, [x, y, base], [x, y, top_z]);
            e.height = top_z - base;
            w.elements.push(e);
        }

        let beams = rows(
            m,
            "SELECT b.id,b.level,t.name,b.ax,b.ay,b.az,b.bx,b.by,b.bz \
             FROM beam b LEFT JOIN member_type t ON t.id=b.mtype ORDER BY b.id",
            &[],
            |r| {
                Ok((
                    n(r, 0)?,
                    n(r, 1)?,
                    t(r, 2)?,
                    [f(r, 3)?, f(r, 4)?, f(r, 5)?, f(r, 6)?, f(r, 7)?, f(r, 8)?],
                ))
            },
        )?;
        for (id, l, ty, p) in beams {
            let z = z0(l);
            w.elements.push(el(
                "beam",
                id,
                l,
                ty,
                [p[0], p[1], z + p[2]],
                [p[3], p[4], z + p[5]],
            ));
        }

        let rooms = rows(
            m,
            "SELECT id,level,name,px,py,height FROM room ORDER BY id",
            &[],
            |r| {
                Ok((
                    n(r, 0)?,
                    n(r, 1)?,
                    r.get::<_, String>(2).map_err(s)?,
                    f(r, 3)?,
                    f(r, 4)?,
                    f(r, 5)?,
                ))
            },
        )?;
        for (id, l, name, x, y, height) in rooms {
            let z = z0(l);
            let mut e = el("room", id, l, None, [x, y, z], [x, y, z]);
            e.name = name;
            e.height = height;
            w.elements.push(e);
        }

        let comps = rows(
            m,
            "SELECT c.id,c.level,t.name,c.x,c.y,c.z FROM comp c LEFT JOIN comp_type t ON t.id=c.ctype ORDER BY c.id",
            &[],
            |r| Ok((n(r, 0)?, n(r, 1)?, t(r, 2)?, f(r, 3)?, f(r, 4)?, f(r, 5)?)),
        )?;
        for (id, l, ty, x, y, z) in comps {
            w.elements
                .push(el("component", id, l, ty, [x, y, z], [x, y, z]));
        }
        Ok(w)
    }
}
