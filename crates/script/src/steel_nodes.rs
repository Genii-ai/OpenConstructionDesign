// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Ready steel connection nodes from the two members they join: `end_plate_connection` and
//! `fin_plate_connection` (beam to a column flange) and `gusset_connection` (brace to a
//! support). Each builds its plates and bolt groups with sensible defaults; sizes can be set.
//! Members are tables `{from = vec3, to = vec3, profile = "IPE 300", roll = "0 deg"}`.

use ddc_ops::Profile;
use mlua::{Lua, Table};

use crate::blocks::{block, Em, Opts};
use crate::values::{err, GroupH, LResult, UP, V3};

/// Bolt hole clearance, m, for the edge distance rule (1.2 x hole diameter).
const HOLE: f64 = 0.002;

struct Mem {
    a: V3,
    b: V3,
    prof: Profile,
    roll: f64,
}

impl Mem {
    fn read(lua: &Lua, o: &Opts, k: &'static str, f: &str) -> LResult<Mem> {
        let Some(t) = o.table(k)? else {
            return err(format!(
                "{f}: needs {k} = {{from = vec3(...), to = vec3(...), profile = \"IPE 300\"}}"
            ));
        };
        let m = Opts::new(k, Some(t), lua)?;
        let (Some(a), Some(b)) = (m.opt_point("from")?, m.opt_point("to")?) else {
            return err(format!("{f}: {k} needs from and to"));
        };
        if matches!(m.value("profile")?, mlua::Value::Nil) {
            return err(format!(
                "{f}: {k} needs a profile, e.g. profile = \"IPE 300\""
            ));
        }
        let prof = m.prof("profile", "")?;
        let roll = m.ang("roll", 0.0)?;
        m.done()?;
        if b.sub(a).len() < 0.05 {
            return err(format!("{f}: {k} is shorter than 50 mm"));
        }
        Ok(Mem { a, b, prof, roll })
    }

    fn axis(&self) -> V3 {
        self.b.sub(self.a).unit().unwrap_or(UP)
    }

    /// Section axes as the member is built: x across the flanges, y along the web depth.
    fn frame(&self) -> (V3, V3, V3) {
        let z = self.axis();
        let mut x = UP.cross(z).unit().unwrap_or(V3::new(1.0, 0.0, 0.0));
        if self.roll != 0.0 {
            let (s, c) = self.roll.sin_cos();
            x = x.scale(c).add(z.cross(x).scale(s));
        }
        (x, z.cross(x), z)
    }

    /// (depth h, width b, web tw, flange tf) of an I or H section, m.
    fn ish(&self, f: &str, k: &str) -> LResult<(f64, f64, f64, f64)> {
        match &self.prof {
            Profile::I { h, b, tw, tf } | Profile::H { h, b, tw, tf } => {
                Ok((h.to_m(), b.to_m(), tw.to_m(), tf.to_m()))
            }
            _ => err(format!(
                "{f}: the {k} must be an I or H section, e.g. HEA 200 or IPE 300"
            )),
        }
    }

    /// Overall (width along x, depth along y) of the section, m.
    fn extent(&self, f: &str, k: &str) -> LResult<(f64, f64)> {
        Ok(match &self.prof {
            Profile::I { h, b, .. }
            | Profile::H { h, b, .. }
            | Profile::C { h, b, .. }
            | Profile::T { h, b, .. } => (b.to_m(), h.to_m()),
            Profile::L { h, b, .. } => (b.to_m(), h.to_m()),
            Profile::Rect { w, h } | Profile::Tube { w, h, .. } => (w.to_m(), h.to_m()),
            Profile::Circle { r } => (2.0 * r.to_m(), 2.0 * r.to_m()),
            Profile::Ring { r_out, .. } => (2.0 * r_out.to_m(), 2.0 * r_out.to_m()),
            _ => return err(format!("{f}: the {k} profile has no plain size")),
        })
    }
}

/// Smallest edge distance from `p` to the outline `poly` (a closed polygon), m.
fn edge_distance(p: V3, poly: &[V3]) -> f64 {
    let mut best = f64::MAX;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let ab = b.sub(a);
        let t = (p.sub(a).dot(ab) / ab.dot(ab).max(1e-18)).clamp(0.0, 1.0);
        best = best.min(p.sub(a.add(ab.scale(t))).len());
    }
    best
}

struct Bolts {
    d: f64,
    edge: f64,
    pitch: f64,
}

impl Bolts {
    fn read(o: &Opts) -> LResult<Bolts> {
        let d = o.len_in("bolt_diameter", 0.020, 0.006, 0.064)?;
        let edge = o.len_in("edge", 0.04, 0.01, 0.3)?;
        let pitch = o.len_in("pitch", 0.07, 0.02, 0.5)?;
        if edge < 1.2 * (d + HOLE) {
            return err(format!(
                "{}: edge is under 1.2 hole diameters ({:.0} mm)",
                o.f,
                1200.0 * (d + HOLE)
            ));
        }
        if pitch < 2.2 * (d + HOLE) {
            return err(format!(
                "{}: pitch is under 2.2 hole diameters ({:.0} mm)",
                o.f,
                2200.0 * (d + HOLE)
            ));
        }
        Ok(Bolts { d, edge, pitch })
    }
}

/// The end of `beam` at the column and the outward normal of the column flange face it meets.
fn beam_at_flange(f: &str, beam: &Mem, col: &Mem, cy: V3) -> LResult<(V3, V3)> {
    let (cz, p0) = (col.axis(), col.a);
    let off = |p: V3| {
        let d = p.sub(p0);
        d.sub(cz.scale(d.dot(cz))).len()
    };
    let (e, far) = if off(beam.a) <= off(beam.b) {
        (beam.a, beam.b)
    } else {
        (beam.b, beam.a)
    };
    let Some(u) = far.sub(e).unit() else {
        return err(format!("{f}: the beam has no length"));
    };
    let c = u.dot(cy);
    if c.abs() < 0.94 {
        return err(format!(
            "{f}: the beam must meet a column flange face (within 20 degrees of the column section depth); \
             turn the column with roll = \"90 deg\" if the beam comes to the other side"
        ));
    }
    Ok((e, cy.scale(c.signum())))
}

/// `end_plate_connection{beam, column, plate_thickness, plate_width, plate_height, bolt_diameter,
/// rows, gauge, pitch, edge, material}`: an end plate on the beam end, bolted to the column flange.
fn end_plate(lua: &Lua, t: Option<Table>) -> LResult<(GroupH, Table)> {
    const F: &str = "end_plate_connection";
    let o = Opts::new(F, t, lua)?;
    let beam = Mem::read(lua, &o, "beam", F)?;
    let col = Mem::read(lua, &o, "column", F)?;
    let (bh, bb, _, _) = beam.ish(F, "beam")?;
    let (ch, cb, _, ctf) = col.ish(F, "column")?;
    let (cx, cy, cz) = col.frame();
    let bolts = Bolts::read(&o)?;
    let tp = o.len_in("plate_thickness", 0.015, 0.006, 0.05)?;
    let rows = o.int("rows", 4, 2, 12)? as usize;
    let mat = o.mat("material", "S355")?;
    let name = o.text("name", "end plate connection")?;
    let (e, n) = beam_at_flange(F, &beam, &col, cy)?;
    let d = e.sub(col.a);
    let (tz, lx) = (d.dot(cz), d.dot(cx));
    let w_def = (bb + 0.03).min(cb - 2.0 * lx.abs());
    let w = o.len("plate_width", w_def)?;
    let hp = o.len("plate_height", bh + 0.06)?;
    let gauge_def = (w - 2.0 * bolts.edge).min(0.10);
    let gauge = o.len("gauge", gauge_def)?;
    o.done()?;
    if rows % 2 != 0 {
        return err(format!("{F}: rows must be even"));
    }
    if lx.abs() + w / 2.0 > cb / 2.0 + 1e-9 || w <= 0.0 {
        return err(format!(
            "{F}: the plate ({:.0} mm wide) does not fit the column flange ({:.0} mm)",
            w * 1e3,
            cb * 1e3
        ));
    }
    let col_len = col.b.sub(col.a).len();
    if tz - hp / 2.0 < -1e-9 || tz + hp / 2.0 > col_len + 1e-9 {
        return err(format!("{F}: the plate runs past the end of the column"));
    }
    if gauge <= 0.0 || gauge + 2.0 * bolts.edge > w + 1e-9 {
        return err(format!(
            "{F}: the bolt gauge and edge distances do not fit a plate {:.0} mm wide",
            w * 1e3
        ));
    }
    let half = rows / 2;
    let last = hp / 2.0 - bolts.edge - (half as f64 - 1.0) * bolts.pitch;
    if last < 0.01 {
        return err(format!(
            "{F}: {rows} rows at {:.0} mm pitch do not fit a plate {:.0} mm high",
            bolts.pitch * 1e3,
            hp * 1e3
        ));
    }
    let face = ch / 2.0;
    let c = col.a.add(cz.scale(tz)).add(cx.scale(lx)).add(n.scale(face));
    let mid = c.add(n.scale(tp / 2.0));
    let corner = |sx: f64, sz: f64| mid.add(cx.scale(sx * w / 2.0)).add(cz.scale(sz * hp / 2.0));
    let mut em = Em::new(lua, F);
    em.panel(
        "plate",
        &[
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        tp,
        &mat,
    )?;
    for side in [-1.0, 1.0] {
        for k in 0..half {
            let z = hp / 2.0 - bolts.edge - k as f64 * bolts.pitch;
            for sx in [-1.0, 1.0] {
                let at = c
                    .add(cx.scale(sx * gauge / 2.0))
                    .add(cz.scale(side * z))
                    .add(n.scale(tp));
                em.bolt(at, n.scale(-1.0), tp + ctf, bolts.d, &mat)?;
            }
        }
    }
    let (g, info) = em.finish(&name)?;
    info.set("beam_end", c.add(n.scale(tp)))?;
    info.set("plate_width", w)?;
    info.set("plate_height", hp)?;
    info.set("bolts", rows * 2)?;
    Ok((g, info))
}

/// `fin_plate_connection{beam, column, fin_thickness, bolts, pitch, edge, bolt_offset, bolt_diameter,
/// material}`: a fin plate welded to the column flange, the beam web bolted to it on its +x side.
fn fin_plate(lua: &Lua, t: Option<Table>) -> LResult<(GroupH, Table)> {
    const F: &str = "fin_plate_connection";
    let o = Opts::new(F, t, lua)?;
    let beam = Mem::read(lua, &o, "beam", F)?;
    let col = Mem::read(lua, &o, "column", F)?;
    let (bh, _, btw, btf) = beam.ish(F, "beam")?;
    let (ch, cb, _, _) = col.ish(F, "column")?;
    let (cx, cy, cz) = col.frame();
    let bolts = Bolts::read(&o)?;
    let tf = o.len_in("fin_thickness", 0.010, 0.006, 0.03)?;
    let count = o.int("bolts", 3, 1, 10)? as usize;
    let setback = o.len_in("bolt_offset", 0.08, 0.03, 0.5)?;
    let mat = o.mat("material", "S355")?;
    let name = o.text("name", "fin plate connection")?;
    o.done()?;
    let (e, n) = beam_at_flange(F, &beam, &col, cy)?;
    let d = e.sub(col.a);
    let (tz, lx) = (d.dot(cz), d.dot(cx));
    let hf = (count as f64 - 1.0) * bolts.pitch + 2.0 * bolts.edge;
    if hf > bh - 2.0 * btf - 0.02 {
        return err(format!(
            "{F}: the fin ({:.0} mm) is taller than the beam web ({:.0} mm)",
            hf * 1e3,
            (bh - 2.0 * btf) * 1e3
        ));
    }
    if lx.abs() + tf / 2.0 > cb / 2.0 {
        return err(format!("{F}: the fin is off the column flange"));
    }
    let lf = setback + bolts.edge;
    let c = col
        .a
        .add(cz.scale(tz))
        .add(cx.scale(lx))
        .add(n.scale(ch / 2.0));
    let pt = |s: f64, z: f64| c.add(n.scale(s)).add(cz.scale(z));
    let mut em = Em::new(lua, F);
    em.panel(
        "plate",
        &[
            pt(0.0, -hf / 2.0),
            pt(lf, -hf / 2.0),
            pt(lf, hf / 2.0),
            pt(0.0, hf / 2.0),
        ],
        tf,
        &mat,
    )?;
    for k in 0..count {
        let z = ((count as f64 - 1.0) / 2.0 - k as f64) * bolts.pitch;
        em.bolt(
            pt(setback, z).sub(cx.scale(tf / 2.0)),
            cx,
            tf + btw,
            bolts.d,
            &mat,
        )?;
    }
    let (g, info) = em.finish(&name)?;
    // the beam web lies against the +x side of the fin
    info.set("beam_end", c.add(cx.scale((tf + btw) / 2.0)))?;
    info.set("fin_length", lf)?;
    info.set("fin_height", hf)?;
    info.set("bolts", count)?;
    Ok((g, info))
}

/// `gusset_connection{brace, support, thickness, bolts, pitch, edge, bolt_diameter, tip_width, material}`: a gusset plate welded to the support and bolted to the brace end, a bolt line on
/// the brace axis through the plate and the two legs of a double angle.
fn gusset(lua: &Lua, t: Option<Table>) -> LResult<(GroupH, Table)> {
    const F: &str = "gusset_connection";
    let o = Opts::new(F, t, lua)?;
    let brace = Mem::read(lua, &o, "brace", F)?;
    let sup = Mem::read(lua, &o, "support", F)?;
    let bolts = Bolts::read(&o)?;
    let tg = o.len_in("thickness", 0.012, 0.006, 0.05)?;
    let count = o.int("bolts", 3, 1, 12)? as usize;
    let mat = o.mat("material", "S355")?;
    let name = o.text("name", "gusset connection")?;
    let (leg_w, leg_t) = match &brace.prof {
        Profile::T { h, tf, .. } => (h.to_m(), tf.to_m()),
        Profile::L { h, t, .. } => (h.to_m(), t.to_m()),
        _ => (brace.extent(F, "brace")?.0, 0.010),
    };
    let tip_w = o.len("tip_width", (leg_w + 0.04).max(0.10))?;
    let (sw, sh) = sup.extent(F, "support")?;
    let (sx, sy, sz) = sup.frame();
    o.done()?;
    // the brace end at the support
    let dist = |p: V3| {
        let d = p.sub(sup.a);
        d.sub(sz.scale(d.dot(sz))).len()
    };
    let (e, far) = if dist(brace.a) <= dist(brace.b) {
        (brace.a, brace.b)
    } else {
        (brace.b, brace.a)
    };
    let Some(bdir) = far.sub(e).unit() else {
        return err(format!("{F}: the brace has no length"));
    };
    let Some(m) = bdir.cross(sz).unit() else {
        return err(format!("{F}: the brace is parallel to the support"));
    };
    if e.sub(sup.a).dot(m).abs() > 0.02 {
        return err(format!(
            "{F}: the brace and support axes do not meet in one plane"
        ));
    }
    // in-plane direction across the support, towards the brace
    let mut q = m.cross(sz).unit().unwrap_or(sx);
    let eo = e.sub(sup.a);
    if eo.dot(q) < 0.0 {
        q = q.scale(-1.0);
    }
    let ext = (q.dot(sx).abs() * sw + q.dot(sy).abs() * sh) / 2.0;
    let bc = bdir.dot(q);
    if bc.abs() < 0.2 {
        return err(format!("{F}: the brace is nearly parallel to the support"));
    }
    // where the brace axis meets the weld line on the support face
    let tt = (ext - eo.dot(q)) / bc;
    if tt > -0.02 {
        return err(format!(
            "{F}: the brace end is not clear of the support face"
        ));
    }
    let foot = e.add(bdir.scale(tt));
    let s_tip = 2.0 * bolts.edge + (count as f64 - 1.0) * bolts.pitch;
    let tip = e.add(bdir.scale(s_tip));
    let mut perp = m.cross(bdir).unit().unwrap_or(sx);
    if perp.dot(sz) < 0.0 {
        perp = perp.scale(-1.0);
    }
    let weld = tip_w + 2.0 * tt.abs() * 0.577;
    let poly = [
        foot.sub(sz.scale(weld / 2.0)),
        foot.add(sz.scale(weld / 2.0)),
        tip.add(perp.scale(tip_w / 2.0)),
        tip.sub(perp.scale(tip_w / 2.0)),
    ];
    let mut em = Em::new(lua, F);
    em.panel("gusset", &poly, tg, &mat)?;
    let min_edge = 1.2 * (bolts.d + HOLE);
    for k in 0..count {
        let p = e.add(bdir.scale(bolts.edge + k as f64 * bolts.pitch));
        if edge_distance(p, &poly) < min_edge - 1e-9 {
            return err(format!(
                "{F}: bolt {} is closer than 1.2 hole diameters to the plate edge; widen tip_width",
                k + 1
            ));
        }
        em.bolt(
            p.sub(m.scale(tg / 2.0 + leg_t)),
            m,
            tg + 2.0 * leg_t,
            bolts.d,
            &mat,
        )?;
    }
    let (g, info) = em.finish(&name)?;
    info.set("brace_end", e)?;
    info.set("tip", tip)?;
    info.set("bolts", count)?;
    Ok((g, info))
}

pub(crate) fn install(lua: &Lua, g: &Table) -> LResult<()> {
    g.set("end_plate_connection", block(lua, end_plate)?)?;
    g.set("fin_plate_connection", block(lua, fin_plate)?)?;
    g.set("gusset_connection", block(lua, gusset)?)?;
    Ok(())
}
