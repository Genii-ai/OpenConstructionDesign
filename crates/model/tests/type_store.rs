// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Type store facade: one typed reference and one assignment path for every category.

use ddc_model::{CompSpec, LayerSpec, Model, TypeKind, TypeRef, WallSpec};

fn layer(t: f64) -> Vec<LayerSpec> {
    vec![LayerSpec {
        material: "Brick".into(),
        thickness: t,
    }]
}

#[test]
fn comp_instances_swap_type_one_undo() {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 3.0).unwrap();
    let f = m.load_library_family("Table").unwrap();
    let types = m.types_of(TypeKind::Comp, Some(f)).unwrap();
    assert!(types.len() >= 2, "the table family has several types");
    assert!(types.iter().all(|t| t.family == Some(f)));
    let (a, b) = (types[0].r, types[1].r);
    let ids = m
        .add_components(&[0.0, 3.0, 6.0].map(|x| CompSpec::at(level, a.id, x, 0.0)))
        .unwrap();
    let before: Vec<_> = ids.iter().map(|&i| m.component_quantities(i).unwrap().bbox).collect();

    m.set_instances_type("comp", &ids[..2], b).unwrap();
    assert_eq!(m.type_ref("comp", ids[0]).unwrap(), Some(b));
    assert_eq!(m.type_ref("comp", ids[1]).unwrap(), Some(b));
    assert_eq!(m.type_ref("comp", ids[2]).unwrap(), Some(a));
    assert_ne!(m.component_quantities(ids[0]).unwrap().bbox, before[0]);
    assert_eq!(m.instances_of(b).unwrap(), vec![("comp", ids[0]), ("comp", ids[1])]);
    assert!(m.check_integrity().unwrap().is_empty());

    // one undo step brings every instance back
    m.undo().unwrap();
    for (i, &id) in ids.iter().enumerate() {
        assert_eq!(m.type_ref("comp", id).unwrap(), Some(a));
        assert_eq!(m.component_quantities(id).unwrap().bbox, before[i]);
    }
    assert!(m.instances_of(b).unwrap().is_empty());

    // a type of another family is refused and changes nothing
    let chair = m.load_library_family("Chair").unwrap();
    let ct = m.types_of(TypeKind::Comp, Some(chair)).unwrap()[0].r;
    let head = m.change_head();
    assert!(m.set_instances_type("comp", &ids, ct).is_err());
    assert_eq!(m.change_head(), head);
    assert!(ids.iter().all(|&id| m.type_ref("comp", id).unwrap() == Some(a)));
}

#[test]
fn facade_assigns_wall_types_and_refuses_other_kinds() {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 3.0).unwrap();
    let thin = m.add_wall_type("W100", &layer(0.1)).unwrap();
    let thick = m.add_wall_type("W300", &layer(0.3)).unwrap();
    let ids: Vec<i64> = [0.0, 2.0]
        .iter()
        .map(|&y| {
            m.add_wall(&WallSpec {
                a: (0.0, y),
                b: (4.0, y),
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type: thin,
                offset0: None,
            })
            .unwrap()
        })
        .collect();
    let to = TypeRef::new(TypeKind::Wall, thick);
    assert!(m.types_of(TypeKind::Wall, None).unwrap().iter().any(|t| t.r == to));
    m.set_instances_type("wall", &ids, to).unwrap();
    assert!(ids.iter().all(|&i| m.type_ref("wall", i).unwrap() == Some(to)));
    m.undo().unwrap();
    assert!(ids
        .iter()
        .all(|&i| m.type_ref("wall", i).unwrap() == Some(TypeRef::new(TypeKind::Wall, thin))));

    // a slab type is not a wall type, and an untyped table has no type
    assert!(m
        .set_instances_type("wall", &ids, TypeRef::new(TypeKind::Slab, thick))
        .is_err());
    assert!(m.set_instances_type("level", &[level], to).is_err());
    assert_eq!(m.type_ref("level", level).unwrap(), None);
}

#[test]
fn facade_renames_duplicates_and_counts_every_kind() {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 3.0).unwrap();
    let wall = TypeRef::new(TypeKind::Wall, m.add_wall_type("W200", &layer(0.2)).unwrap());
    let slab = TypeRef::new(TypeKind::Slab, m.add_slab_type("S200", &layer(0.2)).unwrap());
    let member = TypeRef::new(TypeKind::Member, m.add_catalog_member_type("IPE 300").unwrap());
    let f = m.load_library_family("Table").unwrap();
    let comp = m.types_of(TypeKind::Comp, Some(f)).unwrap()[0].r;
    m.add_components(&[CompSpec::at(level, comp.id, 0.0, 0.0)]).unwrap();

    for t in [wall, slab, member, comp] {
        let name = m.type_info(t).unwrap().unwrap().name;
        let copy = m.duplicate_type_ref(t, &format!("{name} copy")).unwrap();
        assert_eq!(copy.kind, t.kind);
        let info = m.type_info(copy).unwrap().unwrap();
        assert_eq!(info.family, m.type_info(t).unwrap().unwrap().family, "{t:?}");
        assert_eq!(m.type_use_count(copy).unwrap(), 0, "a copy has no instances");
        assert!(m.types_of(t.kind, info.family).unwrap().iter().any(|i| i.r == copy));

        // a name the kind already uses is refused; a free one renames in one undo step
        assert!(m.rename_type(copy, &name).is_err(), "{t:?}");
        assert!(m.duplicate_type_ref(t, &name).is_err(), "{t:?}");
        m.rename_type(copy, "Renamed").unwrap();
        assert_eq!(m.type_info(copy).unwrap().unwrap().name, "Renamed");
        m.undo().unwrap();
        assert_eq!(m.type_info(copy).unwrap().unwrap().name, format!("{name} copy"));
        m.undo().unwrap();
        assert_eq!(m.type_info(copy).unwrap(), None, "undo removes the copy");
    }
    assert_eq!(m.type_use_count(comp).unwrap(), 1);
    assert!(m.check_integrity().unwrap().is_empty());
}

#[test]
fn facade_assigns_ceiling_and_brace_types() {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 3.0).unwrap();
    let s1 = TypeRef::new(TypeKind::Slab, m.add_slab_type("S20", &layer(0.02)).unwrap());
    let s2 = TypeRef::new(TypeKind::Slab, m.add_slab_type("S40", &layer(0.04)).unwrap());
    let ceiling = m
        .add_ceiling(&ddc_model::CeilingSpec {
            level,
            slab_type: s1.id,
            height: 2.7,
            outer: vec![(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)],
            holes: vec![],
        })
        .unwrap();
    assert_eq!(m.instances_of(s1).unwrap(), vec![("ceiling", ceiling)]);
    m.set_instances_type("ceiling", &[ceiling], s2).unwrap();
    assert_eq!(m.type_ref("ceiling", ceiling).unwrap(), Some(s2));
    assert_eq!(m.type_use_count(s1).unwrap(), 0);
    m.undo().unwrap();
    assert_eq!(m.type_ref("ceiling", ceiling).unwrap(), Some(s1));

    let m1 = TypeRef::new(TypeKind::Member, m.add_catalog_member_type("IPE 300").unwrap());
    let m2 = TypeRef::new(TypeKind::Member, m.add_catalog_member_type("IPE 200").unwrap());
    let brace = m
        .add_brace(&ddc_model::BraceSpec {
            level,
            member_type: m1.id,
            a: (0.0, 0.0, 0.0),
            b: (3.0, 0.0, 3.0),
            start: None,
            end: None,
            rotation: 0.0,
        })
        .unwrap();
    m.set_instances_type("brace", &[brace], m2).unwrap();
    assert_eq!(m.instances_of(m2).unwrap(), vec![("brace", brace)]);
    m.undo().unwrap();
    assert_eq!(m.type_ref("brace", brace).unwrap(), Some(m1));
    assert!(m.check_integrity().unwrap().is_empty());
}
