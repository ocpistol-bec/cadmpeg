use std::collections::HashMap;

use cadmpeg_ir::attributes::AttributeValue;
use cadmpeg_ir::features::profiles::{
    PlanarProfileRef, SketchProfileBoundaryUse, SketchProfileRegion,
};
use cadmpeg_ir::geometry::procedural_curves::DirectedParameterRange;
use cadmpeg_ir::math::{Point2, Point3, Vector3};
use cadmpeg_ir::scalar::{Angle, Length};
use cadmpeg_ir::sketches::{
    Sketch, SketchEntity, SketchEntityId, SketchEntityUse, SketchGeometry,
    SketchGeometryDefinition, SketchId, SketchPlacement, SketchProfiles,
};

use super::{
    chord_turn, edge_name, encloses, EdgeName, LoopCurve, ProfileBody, ProfileEdge, ProfileIndex,
    ProfileWire,
};
use crate::feature::{
    PmDcEntityStyleLinkPayload, PmDcKernelEntityLink, PmDcKernelEntityLinkPayload,
    PmDcLinkedHeader, ENTITY_STYLE_LINK_TYPE, KERNEL_ENTITY_LINK_TYPE,
};
use crate::pmdc::PmDcReference;
use crate::record_identity::{Located, RecordTypeId};
use crate::sketch::PmDcSketchEntity;

const NAMING_TYPE: u32 = 38;
const SKETCH_ORDINAL: u32 = 2;
const BODY_ORDINAL: u32 = 30;

fn naming_values(
    naming_type: i64,
    associative_id: i64,
    topology: i64,
) -> Vec<Option<AttributeValue>> {
    let mut values = vec![
        Some(AttributeValue::Reference("sat:brep:entity#-1".into())),
        Some(AttributeValue::Integer(-1)),
        Some(AttributeValue::Reference("sat:brep:entity#-1".into())),
        Some(AttributeValue::Reference("sat:brep:entity#-1".into())),
        Some(AttributeValue::Reference("sat:brep:entity#9".into())),
    ];
    values.extend(
        [naming_type, 0, associative_id, 0, topology]
            .map(|value| Some(AttributeValue::Integer(value))),
    );
    values
}

#[test]
fn edge_naming_attribute_yields_its_naming_type_and_associative_id() {
    assert_eq!(
        edge_name(super::NAMING_ATTRIBUTE, &naming_values(38, 14, 2)),
        Some(EdgeName {
            naming_type: 38,
            associative_id: 14,
        })
    );
    // A vertex name and a truncated attribute name no sketch curve.
    assert_eq!(
        edge_name(super::NAMING_ATTRIBUTE, &naming_values(38, 14, 1)),
        None
    );
    assert_eq!(
        edge_name(super::NAMING_ATTRIBUTE, &naming_values(38, 14, 2)[..9]),
        None
    );
}

#[test]
fn custom_edge_name_requires_its_family_version_and_exact_integer_layout() {
    let mut values = naming_values(44, 7, 2);
    values.splice(
        5..5,
        [
            Some(AttributeValue::String("INV_NMX_GEN_TAG".into())),
            Some(AttributeValue::Integer(1)),
        ],
    );
    assert_eq!(
        edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values),
        Some(EdgeName {
            naming_type: 44,
            associative_id: 7,
        })
    );
    assert_eq!(edge_name(super::NAMING_ATTRIBUTE, &values), None);
    assert_eq!(edge_name("other-attrib", &values), None);
    assert_eq!(
        edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values[..11]),
        None
    );
    values.push(Some(AttributeValue::Integer(0)));
    assert_eq!(edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values), None);
    values.pop();
    values[11] = Some(AttributeValue::Integer(1));
    assert_eq!(edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values), None);
    values[11] = Some(AttributeValue::Integer(2));
    values[6] = Some(AttributeValue::Integer(2));
    assert_eq!(edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values), None);
    values[6] = Some(AttributeValue::Integer(1));
    values[5] = Some(AttributeValue::String("other_family".into()));
    assert_eq!(edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values), None);
    assert_eq!(
        edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &naming_values(44, 7, 2)),
        None
    );
}

fn sketch_id() -> SketchId {
    SketchId::mint("inventor:design:sketch#segment-2").expect("sketch id")
}

fn entity(ordinal: u32, definition: SketchGeometryDefinition) -> SketchEntity {
    SketchEntity::new(
        SketchEntityId::mint(format!("inventor:design:sketch-entity#segment-{ordinal}"))
            .expect("entity id"),
        sketch_id(),
        SketchGeometry::try_from(definition).expect("sketch geometry"),
    )
    .with_native_ref(Some(format!(
        "inventor:pmdc:sketch-entity#segment-{ordinal}"
    )))
}

/// A 20 mm square from the origin with a 3 mm circle at its center, on the
/// model XY plane. Square sides are entities 11 through 14; the circle is 15.
fn square_with_hole() -> (Sketch, Vec<SketchEntity>) {
    let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
    let mut entities = (0..4)
        .map(|side| {
            let (start, end) = (corners[side], corners[(side + 1) % 4]);
            entity(
                11 + u32::try_from(side).expect("side fits"),
                SketchGeometryDefinition::Line {
                    start: Point2::new(start.0, start.1),
                    end: Point2::new(end.0, end.1),
                },
            )
        })
        .collect::<Vec<_>>();
    entities.push(entity(
        15,
        SketchGeometryDefinition::Circle {
            center: Point2::new(10.0, 10.0),
            radius: Length::new(3.0).expect("radius"),
        },
    ));
    let uses = |range: std::ops::Range<usize>| {
        entities[range]
            .iter()
            .map(|entity| SketchEntityUse {
                entity: entity.id().clone(),
                reversed: false,
            })
            .collect::<Vec<_>>()
    };
    let sketch = Sketch {
        id: sketch_id(),
        name: None,
        configuration: None,
        visible: None,
        placement: SketchPlacement::try_resolved(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
        .expect("placement"),
        profiles: SketchProfiles::try_from(vec![uses(0..4), uses(4..5)]).expect("profiles"),
        native_ref: Some("inventor:pmdc:sketch#segment-2".into()),
    };
    (sketch, entities)
}

fn edge(associative_id: i64, start: (f64, f64), end: (f64, f64)) -> ProfileEdge {
    ProfileEdge {
        spline: None,
        name: Some(EdgeName {
            naming_type: i64::from(NAMING_TYPE),
            associative_id,
        }),
        start: Point3::new(start.0, start.1, 0.0),
        end: Point3::new(end.0, end.1, 0.0),
        middle: None,
    }
}

/// An edge whose carrier passes through `middle` halfway along it.
fn edge_through(
    associative_id: i64,
    start: (f64, f64),
    middle: (f64, f64),
    end: (f64, f64),
) -> ProfileEdge {
    ProfileEdge {
        spline: None,
        middle: Some(Point3::new(middle.0, middle.1, 0.0)),
        ..edge(associative_id, start, end)
    }
}

fn kernel_link(ordinal: u32, entity_id: u32) -> PmDcKernelEntityLink {
    Located::new(
        PmDcKernelEntityLinkPayload {
            save_version_major: 22,
            header_value: 0,
            header_id: 0,
            selection_source: 0,
            state: 4,
            body: PmDcReference::new(BODY_ORDINAL + 1, true).expect("body reference"),
            entity_id,
            entity_type: NAMING_TYPE,
        },
        RecordTypeId::from_bytes(KERNEL_ENTITY_LINK_TYPE),
        cadmpeg_ir::identity_key!("segment"),
        ordinal,
    )
}

/// Profile wires for the square (key 7) and the circle (key 8). The square
/// wire starts its sides at `square_start`.
fn profile_body(square_start: (f64, f64)) -> ProfileBody {
    ProfileBody {
        segment_token: cadmpeg_ir::identity_key!("segment"),
        record_ordinal: BODY_ORDINAL,
        wires: vec![
            ProfileWire {
                key: 7,
                edges: vec![
                    edge(1, square_start, (20.0, 0.0)),
                    edge(2, (20.0, 0.0), (20.0, 20.0)),
                    edge(3, (20.0, 20.0), (0.0, 20.0)),
                    edge(4, (0.0, 20.0), (0.0, 0.0)),
                ],
            },
            ProfileWire {
                key: 8,
                // The circle runs through two half edges.
                edges: vec![
                    edge(5, (13.0, 10.0), (7.0, 10.0)),
                    edge(5, (7.0, 10.0), (13.0, 10.0)),
                ],
            },
        ],
    }
}

fn index<'a>(
    bodies: &'a [ProfileBody],
    links: &'a [PmDcKernelEntityLink],
    entities: &'a [SketchEntity],
) -> ProfileIndex<'a> {
    let mut index = ProfileIndex::new(bodies, links, &[], &[], entities);
    index.curves = (1..=8)
        .map(|id| {
            (
                ("segment", SKETCH_ORDINAL, id),
                Some(format!("inventor:design:sketch-entity#segment-{}", 10 + id)),
            )
        })
        .collect::<HashMap<_, _>>();
    index
}

#[test]
fn a_profile_face_loop_uses_its_body_key_and_custom_edge_names() {
    use cadmpeg_asm::brep::{records::BodyNativeKey, AsmBrep};
    use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
    use cadmpeg_ir::attributes::{AttributeTarget, SourceAttribute};
    use cadmpeg_ir::topology::{
        Coedge, Edge, EdgeCarrier, Face, FaceLoops, Loop, LoopBoundary, LoopRing, Region, Sense,
        Shell, Vertex,
    };

    let id = |index| format!("inventor:brep:entity#{index}");
    let mut brep = AsmBrep::default();
    brep.regions.push(Region {
        id: id(2).try_into().expect("synthetic identity"),
        body: id(1).try_into().expect("synthetic identity"),
        shells: vec![id(3).try_into().expect("synthetic identity")],
        native_ref: None,
    });
    brep.shells.push(Shell::new(
        id(3).try_into().expect("synthetic identity"),
        id(2).try_into().expect("synthetic identity"),
    ));
    brep.faces.push(Face {
        id: id(4).try_into().expect("synthetic identity"),
        shell: id(3).try_into().expect("synthetic identity"),
        surface: id(6).try_into().expect("synthetic identity"),
        sense: Sense::Forward,
        loops: FaceLoops::Classified {
            outer: id(5).try_into().expect("synthetic identity"),
            inner: vec![],
        },
        name: None,
        color: None,
        tolerance: None,
        native_ref: None,
    });
    brep.loops.push(Loop {
        id: id(5).try_into().expect("synthetic identity"),
        face: id(4).try_into().expect("synthetic identity"),
        boundary: LoopBoundary::Ring(
            LoopRing::new(
                (21..25)
                    .map(|i| id(i).try_into().expect("synthetic identity"))
                    .collect(),
                vec![],
            )
            .expect("synthetic profile fixture"),
        ),
        native_ref: None,
    });
    let points = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
    for (i, (x, y)) in (0..4).zip(points) {
        brep.points.push(
            serde_json::from_value(serde_json::json!({
                "id": id(41+i), "position": {"x": x, "y": y, "z": 0.0}
            }))
            .expect("synthetic profile fixture"),
        );
        brep.vertices.push(Vertex {
            id: id(31 + i).try_into().expect("synthetic identity"),
            point: id(41 + i).try_into().expect("synthetic identity"),
            tolerance: None,
            native_ref: None,
        });
        brep.edges.push(Edge {
            id: id(11 + i).try_into().expect("synthetic identity"),
            carrier: EdgeCarrier::unbounded(None),
            ends: Some(cadmpeg_ir::topology::EdgeEnds::new(
                id(31 + i).try_into().expect("synthetic identity"),
                id(31 + (i + 1) % 4).try_into().expect("synthetic identity"),
            )),
            tolerance: None,
            native_ref: None,
        });
        brep.coedges.push(Coedge {
            id: id(21 + i).try_into().expect("synthetic identity"),
            owner_loop: id(5).try_into().expect("synthetic identity"),
            edge: id(11 + i).try_into().expect("synthetic identity"),
            radial_next: id(21 + i).try_into().expect("synthetic identity"),
            sense: Sense::Forward,
            pcurves: vec![],
            use_curve: None,
            native_ref: None,
        });
        let mut values = naming_values(i64::from(NAMING_TYPE), i64::from(i + 1), 2);
        values.splice(
            5..5,
            [
                Some(AttributeValue::String("INV_NMX_GEN_TAG".into())),
                Some(AttributeValue::Integer(1)),
            ],
        );
        brep.attributes.push(SourceAttribute {
            id: format!("inventor:brep:attribute#{}", 51 + i)
                .try_into()
                .expect("synthetic profile fixture"),
            target: AttributeTarget::Edge(id(11 + i).try_into().expect("synthetic identity"))
                .into(),
            name: super::CUSTOM_NAMING_ATTRIBUTE.into(),
            values,
            native_ref: None,
        });
    }
    brep.attributes.push(SourceAttribute {
        id: "inventor:brep:attribute#60"
            .try_into()
            .expect("synthetic identity"),
        target: AttributeTarget::Edge(id(11).try_into().expect("synthetic identity")).into(),
        name: super::CUSTOM_NAMING_ATTRIBUTE.into(),
        values: vec![Some(AttributeValue::Integer(0)); 5]
            .into_iter()
            .chain([Some(AttributeValue::String("other_family".into()))])
            .collect(),
        native_ref: None,
    });
    brep.body_native_keys.push(BodyNativeKey {
        source_namespace: cadmpeg_asm::brep::records::identity::NativeRecordNamespace::new(
            cadmpeg_asm::asm_format!("inventor"),
        ),
        record_index: 1,
        body: id(1).try_into().expect("synthetic identity"),
        body_ordinal: 0,
        source_brep: None,
        asm_body_key: Some(7),
    });
    let arena = DecodeArena::new();
    let (ctx, _) = DecodeContext::from_root_bytes(&[], &arena, &DecodePolicy::service())
        .expect("synthetic profile fixture");
    let wires = super::profile_wires(&ctx, &brep).expect("synthetic profile fixture");
    assert_eq!(wires, vec![profile_body((0.0, 0.0)).wires.remove(0)]);
    brep.coedges.pop();
    let wires = super::profile_wires(&ctx, &brep).expect("synthetic profile fixture");
    assert_eq!(wires.len(), 1);
    assert_eq!(wires[0].key, 7);
    assert!(wires[0].edges.is_empty());
}

#[test]
fn custom_edge_names_restore_a_selected_loop_that_the_sketch_table_lacks() {
    let (mut sketch, entities) = square_with_hole();
    sketch.profiles = SketchProfiles::default();
    let mut body = profile_body((0.0, 0.0));
    for (offset, edge) in body.wires[0].edges.iter_mut().enumerate() {
        let associative_id = i64::try_from(offset + 1).expect("fixture id");
        let mut values = naming_values(i64::from(NAMING_TYPE), associative_id, 2);
        values.splice(
            5..5,
            [
                Some(AttributeValue::String("INV_NMX_GEN_TAG".into())),
                Some(AttributeValue::Integer(1)),
            ],
        );
        edge.name = edge_name(super::CUSTOM_NAMING_ATTRIBUTE, &values);
    }
    let bodies = [body];
    let links = [kernel_link(20, 7)];
    let index = index(&bodies, &links, &entities);
    let profile = index
        .regions("segment", SKETCH_ORDINAL, &sketch, &[20])
        .expect("selected square resolves");
    let PlanarProfileRef::SketchRegions { regions, .. } = profile else {
        panic!("profile regions");
    };
    assert_eq!(
        regions.as_slice(),
        [SketchProfileRegion::loops(0, vec![]).expect("region")]
    );
    let added = index.into_added_profiles();
    let loops = &added[sketch.id.as_str()];
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].len(), 4);
    for (use_, entity) in loops[0].iter().zip(&entities[..4]) {
        assert_eq!(&use_.entity, entity.id());
        assert!(!use_.reversed);
    }
}

#[test]
fn a_loop_inside_another_selected_loop_is_a_hole_of_its_region() {
    let (sketch, entities) = square_with_hole();
    let bodies = [profile_body((0.0, 0.0))];
    let links = [kernel_link(20, 7), kernel_link(21, 8)];
    let index = index(&bodies, &links, &entities);
    let profile = index
        .regions("segment", SKETCH_ORDINAL, &sketch, &[20, 21])
        .expect("resolved profile");
    let PlanarProfileRef::SketchRegions { regions, .. } = profile else {
        panic!("profile regions");
    };
    assert_eq!(
        regions.as_slice(),
        [SketchProfileRegion::loops(0, vec![1]).expect("region")]
    );
    // The circle alone selects the disc.
    let disc = index
        .regions("segment", SKETCH_ORDINAL, &sketch, &[21])
        .expect("resolved disc");
    let PlanarProfileRef::SketchRegions { regions, .. } = disc else {
        panic!("profile regions");
    };
    assert_eq!(
        regions.as_slice(),
        [SketchProfileRegion::loops(1, Vec::new()).expect("region")]
    );
}

/// A raw sketch entity record of `kind` at `ordinal`, in the sketch or block
/// definition at one-based `sketch`.
fn raw_entity(ordinal: u32, sketch: u32, kind: &serde_json::Value) -> PmDcSketchEntity {
    serde_json::from_value(serde_json::json!({
        "id": format!("inventor:pmdc:sketch-entity#segment-{ordinal}"),
        "type_id": "3bdf52ced011d0d20008ccbc0663dc09",
        "segment_token": "segment",
        "record_ordinal": ordinal,
        "save_version_major": 22,
        "header": {
            "header_value": 0,
            "header_id": 0,
            "flags": 0,
            "source_index": 0,
            "next": {"index": 0, "qualified": false},
            "context": {"index": 0, "qualified": false},
        },
        "entity_flags": 0,
        "sketch": {"index": sketch, "qualified": true},
        "kind": kind,
    }))
    .expect("raw sketch entity")
}

#[test]
fn a_curve_that_a_block_instance_places_resolves_through_the_instance_identifiers() {
    let (mut sketch, mut entities) = square_with_hole();
    // Block instance 16 places definition record 40, whose circle 41 has
    // radius 0.3 cm about the definition origin, at (1, 1) cm.
    let instance = raw_entity(
        16,
        SKETCH_ORDINAL + 1,
        &serde_json::json!({
            "form": "block_instance",
            "definition": {"index": 41, "qualified": true},
            "group": {"index": 0, "qualified": false},
            "masks": [0x0111, 0x00ca],
            "placement": [[1.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0]],
            "value": 1,
        }),
    );
    let circle = raw_entity(
        41,
        41,
        &serde_json::json!({
            "form": "circle",
            "points": {
                "marker": 2,
                "metadata": {"values": [2, 0], "width": "u32"},
                "references": [
                    {"index": 0, "qualified": false},
                    {"index": 0, "qualified": false},
                ],
            },
            "auxiliary": [],
            "center": {"index": 41, "qualified": true},
            "radius": 0.3,
            "state": 1,
        }),
    );
    let placed = SketchEntity::new(
        crate::sketch::block_curve_id(&instance, &circle).expect("placed curve id"),
        sketch_id(),
        entities[4].geometry.clone(),
    )
    .with_native_ref(Some(circle.id()));
    entities[4] = placed.clone();
    sketch.profiles = SketchProfiles::try_from(vec![
        entities[..4]
            .iter()
            .map(|entity| SketchEntityUse {
                entity: entity.id().clone(),
                reversed: false,
            })
            .collect(),
        vec![SketchEntityUse {
            entity: placed.id().clone(),
            reversed: false,
        }],
    ])
    .expect("profiles");
    // The instance's associative identifier is 10, so its first placed
    // curve, the circle, is 12.
    let instance_link = Located::new(
        PmDcEntityStyleLinkPayload {
            save_version_major: 22,
            header: PmDcLinkedHeader {
                header_value: 0,
                header_id: 0,
                values: [0; 2],
                flags_extension: None,
                owner: PmDcReference::new(17, true).expect("owner reference"),
                parent: PmDcReference::new(0, false).expect("null reference"),
                next: PmDcReference::new(0, false).expect("null reference"),
            },
            value: 0,
            associative_id: 10,
            entity_type: 0x0800_0000,
        },
        RecordTypeId::from_bytes(ENTITY_STYLE_LINK_TYPE),
        cadmpeg_ir::identity_key!("segment"),
        60,
    );
    let mut body = profile_body((0.0, 0.0));
    for edge in &mut body.wires[1].edges {
        edge.name = Some(EdgeName {
            naming_type: i64::from(NAMING_TYPE),
            associative_id: 12,
        });
    }
    let bodies = [body];
    let links = [kernel_link(20, 7), kernel_link(21, 8)];
    let raw = [instance, circle];
    let style_links = [instance_link];
    let mut index = ProfileIndex::new(&bodies, &links, &style_links, &raw, &entities);
    for id in 1..=4 {
        index.curves.insert(
            ("segment", SKETCH_ORDINAL, id),
            Some(format!("inventor:design:sketch-entity#segment-{}", 10 + id)),
        );
    }
    let profile = index
        .regions("segment", SKETCH_ORDINAL, &sketch, &[20, 21])
        .expect("resolved profile");
    let PlanarProfileRef::SketchRegions { regions, .. } = profile else {
        panic!("profile regions");
    };
    assert_eq!(
        regions.as_slice(),
        [SketchProfileRegion::loops(0, vec![1]).expect("region")]
    );
}

#[test]
fn a_wire_that_does_not_close_leaves_the_selection_unresolved() {
    let (sketch, entities) = square_with_hole();
    let bodies = [profile_body((5.0, 0.0))];
    let links = [kernel_link(20, 7)];
    let index = index(&bodies, &links, &entities);
    assert!(index
        .regions("segment", SKETCH_ORDINAL, &sketch, &[20])
        .is_none());
}

/// A dense polyline through each curve of a closed loop.
fn loop_polylines(curves: &[LoopCurve]) -> Vec<Vec<Point2>> {
    // The 256 chords of each arc in these tests stay within 4e-5 of it, far
    // inside the 0.01 band that the test skips.
    curves
        .iter()
        .map(|curve| match *curve {
            LoopCurve::Arc {
                center,
                radius,
                start_angle,
                sweep,
            } => (0..=256)
                .map(|step| {
                    let angle = sweep.mul_add(f64::from(step) / 256.0, start_angle);
                    Point2::new(
                        radius.mul_add(angle.cos(), center.u),
                        radius.mul_add(angle.sin(), center.v),
                    )
                })
                .collect::<Vec<_>>(),
            _ => {
                let (start, end) = curve.ends();
                vec![start, end]
            }
        })
        .collect()
}

/// The winding number of a closed loop about `point`, from its polylines.
fn polyline_winding(polylines: &[Vec<Point2>], point: Point2) -> f64 {
    let mut turns = 0.0;
    for pair in polylines.iter().flat_map(|polyline| polyline.windows(2)) {
        turns += chord_turn(pair[0], pair[1], point);
    }
    turns / std::f64::consts::TAU
}

#[test]
fn an_arc_turns_by_its_chord_and_the_segment_it_bounds() {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let arc = |center: (f64, f64), radius: f64, start_angle: f64, sweep: f64| LoopCurve::Arc {
        center: Point2::new(center.0, center.1),
        radius,
        start_angle,
        sweep,
    };
    let radius = 0.5_f64.sqrt();
    // From (1, 0) over the top to (0, 0), on the circle about (0.5, -0.5).
    let upper = arc((0.5, -0.5), radius, FRAC_PI_4, FRAC_PI_2);
    let loops = [
        // A lens: back along the circle about (0.5, 0.5).
        vec![upper, arc((0.5, 0.5), radius, -3.0 * FRAC_PI_4, FRAC_PI_2)],
        // A crescent: back the long way around that circle.
        vec![upper, arc((0.5, 0.5), radius, -3.0 * FRAC_PI_4, -1.5 * PI)],
    ];
    for curves in &loops {
        let polylines = loop_polylines(curves);
        for i in 0..=40 {
            for j in 0..=40 {
                let point = Point2::new(
                    f64::from(i).mul_add(0.05, -0.5),
                    f64::from(j).mul_add(0.05, -1.0),
                );
                let near_curve = [(0.5, -0.5), (0.5, 0.5)].iter().any(|center| {
                    ((point.u - center.0).hypot(point.v - center.1) - radius).abs() < 1.0e-2
                });
                if near_curve {
                    continue;
                }
                assert_eq!(
                    encloses(curves, point),
                    Some(polyline_winding(&polylines, point).round() != 0.0),
                    "{point:?}"
                );
            }
        }
    }
    // A point inside the circle of an arc but on the far side of its chord.
    let crescent = [
        arc((0.5, 0.726), 0.882, -2.174, 1.206),
        arc((0.5, -0.417), 0.651, 0.695, -4.531),
    ];
    assert_eq!(encloses(&crescent, Point2::new(0.898, 0.053)), Some(false));
}

#[test]
fn a_ring_along_parts_of_curves_is_a_trimmed_region() {
    // A divider from (10, 0) to (10, 20) splits the square; the selection is
    // its left half.
    let (sketch, mut entities) = square_with_hole();
    entities.push(entity(
        16,
        SketchGeometryDefinition::Line {
            start: Point2::new(10.0, 0.0),
            end: Point2::new(10.0, 20.0),
        },
    ));
    let bodies = [ProfileBody {
        segment_token: cadmpeg_ir::identity_key!("segment"),
        record_ordinal: BODY_ORDINAL,
        wires: vec![ProfileWire {
            key: 9,
            edges: vec![
                edge(1, (0.0, 0.0), (10.0, 0.0)),
                edge(6, (10.0, 0.0), (10.0, 20.0)),
                edge(3, (10.0, 20.0), (0.0, 20.0)),
                edge(4, (0.0, 20.0), (0.0, 0.0)),
            ],
        }],
    }];
    let links = [kernel_link(20, 9)];
    let index = index(&bodies, &links, &entities);
    let profile = index
        .regions("segment", SKETCH_ORDINAL, &sketch, &[20])
        .expect("resolved profile");
    let PlanarProfileRef::SketchRegions { regions, .. } = profile else {
        panic!("profile regions");
    };
    let boundary_use = |ordinal: u32, range: [f64; 2]| SketchProfileBoundaryUse {
        entity: SketchEntityId::mint(format!("inventor:design:sketch-entity#segment-{ordinal}"))
            .expect("entity id"),
        parameter_range: DirectedParameterRange::new(range).expect("range"),
        reversed: false,
    };
    assert_eq!(
        regions.as_slice(),
        [SketchProfileRegion::trimmed(
            vec![
                boundary_use(11, [0.0, 0.5]),
                boundary_use(16, [0.0, 1.0]),
                boundary_use(13, [0.5, 1.0]),
                boundary_use(14, [0.0, 1.0]),
            ],
            Vec::new(),
        )
        .expect("region")]
    );
}

fn boundary_use(ordinal: u32, range: [f64; 2], reversed: bool) -> SketchProfileBoundaryUse {
    SketchProfileBoundaryUse {
        entity: SketchEntityId::mint(format!("inventor:design:sketch-entity#segment-{ordinal}"))
            .expect("entity id"),
        parameter_range: DirectedParameterRange::new(range).expect("range"),
        reversed,
    }
}

fn trimmed_boundary(
    sketch: &Sketch,
    entities: &[SketchEntity],
    edges: Vec<ProfileEdge>,
) -> Vec<SketchProfileBoundaryUse> {
    let bodies = [ProfileBody {
        segment_token: cadmpeg_ir::identity_key!("segment"),
        record_ordinal: BODY_ORDINAL,
        wires: vec![ProfileWire { key: 9, edges }],
    }];
    let links = [kernel_link(20, 9)];
    let index = index(&bodies, &links, entities);
    let profile = index
        .regions("segment", SKETCH_ORDINAL, sketch, &[20])
        .expect("resolved profile");
    let PlanarProfileRef::SketchRegions { regions, .. } = profile else {
        panic!("profile regions");
    };
    let [region] = regions.as_slice() else {
        panic!("one region");
    };
    let SketchProfileRegion::Trimmed {
        outer_boundary,
        hole_boundaries,
    } = region
    else {
        panic!("trimmed region");
    };
    assert!(hole_boundaries.is_empty());
    outer_boundary.to_vec()
}

#[test]
fn an_arc_piece_entered_at_its_start_angle_runs_forward() {
    use std::f64::consts::FRAC_PI_2;
    // The right half of a circle about (10, 10) from (10, 0) to (10, 20),
    // closed below the middle by a radius along v = 10 and the lower half of
    // the diameter. The wire enters the arc a hair below its start angle.
    let (sketch, mut entities) = square_with_hole();
    entities.extend([
        entity(
            16,
            SketchGeometryDefinition::Arc {
                center: Point2::new(10.0, 10.0),
                radius: Length::new(10.0).expect("radius"),
                start_angle: Angle::new(-FRAC_PI_2).expect("angle"),
                end_angle: Angle::new(FRAC_PI_2).expect("angle"),
            },
        ),
        entity(
            17,
            SketchGeometryDefinition::Line {
                start: Point2::new(10.0, 10.0),
                end: Point2::new(20.0, 10.0),
            },
        ),
        entity(
            18,
            SketchGeometryDefinition::Line {
                start: Point2::new(10.0, 0.0),
                end: Point2::new(10.0, 20.0),
            },
        ),
    ]);
    let boundary = trimmed_boundary(
        &sketch,
        &entities,
        vec![
            edge(6, (10.0 - 1.0e-12, 0.0), (20.0, 10.0)),
            edge(7, (20.0, 10.0), (10.0, 10.0)),
            edge(8, (10.0, 10.0), (10.0, 0.0)),
        ],
    );
    assert_eq!(
        boundary,
        [
            boundary_use(16, [-FRAC_PI_2, 0.0], false),
            boundary_use(17, [0.0, 1.0], true),
            boundary_use(18, [0.0, 0.5], true),
        ]
    );
}

#[test]
fn a_ring_along_part_of_a_circle_runs_through_the_edge_middle() {
    use std::f64::consts::{FRAC_PI_2, PI};
    // The right half of the 3 mm circle, closed by its vertical diameter.
    let (sketch, mut entities) = square_with_hole();
    entities.push(entity(
        16,
        SketchGeometryDefinition::Line {
            start: Point2::new(10.0, 7.0),
            end: Point2::new(10.0, 13.0),
        },
    ));
    let boundary = trimmed_boundary(
        &sketch,
        &entities,
        vec![
            edge_through(5, (10.0, 7.0), (13.0, 10.0), (10.0, 13.0)),
            edge(6, (10.0, 13.0), (10.0, 7.0)),
        ],
    );
    assert_eq!(boundary.len(), 2);
    let range = boundary[0].parameter_range.endpoints();
    assert!((range[0] - 3.0 * FRAC_PI_2).abs() < 1.0e-12, "{range:?}");
    assert!((range[1] - range[0] - PI).abs() < 1.0e-12, "{range:?}");
    assert!(!boundary[0].reversed);
    assert_eq!(boundary[1], boundary_use(16, [0.0, 1.0], true));
}

#[test]
fn a_closed_spline_profile_requires_the_full_named_carrier() {
    use cadmpeg_ir::geometry::{nurbs::NurbsCurve, pcurve::PcurveNurbs};
    let knots = vec![0., 0., 1., 2., 3., 4., 4.];
    let points = vec![
        Point2::new(0., 0.),
        Point2::new(2., 0.),
        Point2::new(2., 2.),
        Point2::new(0., 2.),
        Point2::new(0., 0.),
    ];
    let curve = PcurveNurbs::from_lanes(1, knots.clone(), points.clone(), None, true)
        .expect("synthetic spline profile");
    let carrier = NurbsCurve::from_lanes(
        1,
        knots,
        points.iter().map(|p| Point3::new(p.u, p.v, 0.)).collect(),
        None,
        true,
    )
    .expect("synthetic spline profile");
    let frame = super::SketchFrame {
        origin: Point3::new(0., 0., 0.),
        normal: Vector3::new(0., 0., 1.),
        u_axis: Vector3::new(1., 0., 0.),
        v_axis: Vector3::new(0., 1., 0.),
    };
    assert!(super::closed_spline_matches(
        &frame,
        &curve,
        &carrier,
        [0., 4.]
    ));
    assert!(!super::closed_spline_matches(
        &frame,
        &curve,
        &carrier,
        [0., 3.]
    ));
    let mut changed = carrier.clone();
    changed
        .try_map_control_points(|i, p| {
            let p = *p.as_raw();
            cadmpeg_ir::features::geometry::FinitePoint3::new(Point3::new(
                p.x + if i == 1 { 1. } else { 0. },
                p.y,
                p.z,
            ))
            .ok_or(())
        })
        .expect("synthetic spline profile");
    assert!(!super::closed_spline_matches(
        &frame,
        &curve,
        &changed,
        [0., 4.]
    ));
    let tilted = super::SketchFrame {
        origin: Point3::new(0., 0., 1.),
        ..frame
    };
    assert!(!super::closed_spline_matches(
        &tilted,
        &curve,
        &carrier,
        [0., 4.]
    ));
}

#[test]
fn a_named_closed_spline_binds_one_profile_and_rejects_other_selections() {
    use cadmpeg_ir::geometry::{nurbs::NurbsCurve, pcurve::PcurveNurbs};
    let knots = vec![0., 0., 1., 2., 3., 4., 4.];
    let points = vec![
        Point2::new(0., 0.),
        Point2::new(2., 0.),
        Point2::new(2., 2.),
        Point2::new(0., 2.),
        Point2::new(0., 0.),
    ];
    let curve = PcurveNurbs::from_lanes(1, knots.clone(), points.clone(), None, true)
        .expect("synthetic spline profile");
    let carrier = NurbsCurve::from_lanes(
        1,
        knots,
        points.iter().map(|p| Point3::new(p.u, p.v, 0.)).collect(),
        None,
        true,
    )
    .expect("synthetic spline profile");
    let entities = [entity(11, SketchGeometryDefinition::Nurbs { curve })];
    let (mut sketch, _) = square_with_hole();
    sketch.profiles = SketchProfiles::try_from(vec![vec![SketchEntityUse {
        entity: entities[0].id().clone(),
        reversed: false,
    }]])
    .expect("synthetic spline profile");
    let mut profile_edge = edge(1, (0., 0.), (0., 0.));
    profile_edge.spline = Some(Box::new((carrier, [0., 4.])));
    let mut body = profile_body((0., 0.));
    body.wires = vec![ProfileWire {
        key: 7,
        edges: vec![profile_edge],
    }];
    let bodies = [body.clone()];
    let links = [kernel_link(20, 7)];
    let selected = index(&bodies, &links, &entities)
        .regions("segment", SKETCH_ORDINAL, &sketch, &[20])
        .expect("exact spline profile");
    assert_eq!(
        selected,
        PlanarProfileRef::sketch_regions(
            sketch.id.clone(),
            vec![SketchProfileRegion::loops(0, Vec::new()).expect("synthetic spline profile")]
        )
        .expect("synthetic spline profile")
    );
    for change in 0..5 {
        let mut changed = body.clone();
        match change {
            0 => {
                changed.wires[0].edges[0]
                    .name
                    .as_mut()
                    .expect("synthetic spline profile")
                    .associative_id = 2;
            }
            1 => {
                changed.wires[0].edges[0]
                    .spline
                    .as_mut()
                    .expect("synthetic spline profile")
                    .1 = [0., 3.];
            }
            2 => changed.wires[0].key = 8,
            3 => changed.wires[0].edges[0].end = Point3::new(1., 0., 0.),
            _ => changed.wires.push(changed.wires[0].clone()),
        }
        let bodies = [changed];
        assert!(index(&bodies, &links, &entities)
            .regions("segment", SKETCH_ORDINAL, &sketch, &[20])
            .is_none());
    }
}

fn region_list(profile: Option<PlanarProfileRef>) -> Vec<SketchProfileRegion> {
    let Some(PlanarProfileRef::SketchRegions { regions, .. }) = profile else {
        panic!("profile regions");
    };
    regions.as_slice().to_vec()
}

#[test]
fn material_covers_an_unselected_loop_with_a_face_of_its_own() {
    let (sketch, entities) = square_with_hole();
    let bodies = [profile_body((0.0, 0.0))];
    let links = [kernel_link(20, 7), kernel_link(21, 8)];
    let index = index(&bodies, &links, &entities);
    let region =
        |outer, holes: &[u32]| SketchProfileRegion::loops(outer, holes.to_vec()).expect("region");
    // The square alone bounds the material, which covers the circle in it.
    assert_eq!(
        region_list(index.material("segment", SKETCH_ORDINAL, &sketch, &[20])),
        [region(0, &[1]), region(1, &[])]
    );
    // The section reading keeps the selected rings alone.
    assert_eq!(
        region_list(index.regions("segment", SKETCH_ORDINAL, &sketch, &[20])),
        [region(0, &[])]
    );
    // A selected circle is a hole, and no unselected loop remains.
    assert_eq!(
        region_list(index.material("segment", SKETCH_ORDINAL, &sketch, &[20, 21])),
        [region(0, &[1])]
    );
    assert_eq!(
        region_list(index.material("segment", SKETCH_ORDINAL, &sketch, &[21])),
        [region(1, &[])]
    );
}

#[test]
fn material_lists_the_selected_rings_alone_when_a_sketch_curve_lies_outside_the_loops() {
    let (sketch, mut entities) = square_with_hole();
    entities.push(entity(
        30,
        SketchGeometryDefinition::Line {
            start: Point2::new(2.0, 2.0),
            end: Point2::new(6.0, 2.0),
        },
    ));
    let bodies = [profile_body((0.0, 0.0))];
    let links = [kernel_link(20, 7), kernel_link(21, 8)];
    let index = index(&bodies, &links, &entities);
    // The unselected circle lies in the material, and the open line can cut it.
    assert_eq!(
        region_list(index.material("segment", SKETCH_ORDINAL, &sketch, &[20])),
        [SketchProfileRegion::loops(0, vec![]).expect("region")]
    );
    assert_eq!(
        region_list(index.regions("segment", SKETCH_ORDINAL, &sketch, &[20])),
        [SketchProfileRegion::loops(0, vec![]).expect("region")]
    );
    // With no unselected loop in the material, the open line changes nothing.
    assert_eq!(
        region_list(index.material("segment", SKETCH_ORDINAL, &sketch, &[20, 21])),
        [SketchProfileRegion::loops(0, vec![1]).expect("region")]
    );
    assert!(index.into_added_profiles().is_empty());
}

mod native_curves;

// ---------------------------------------------------------------------------
// The sheet-metal face label, which restores its plate as a join extrude.
//
// The feature test helpers run on the `generated` segment, so the face
// fixture builds its sketch, kernel link, and wire body on that segment too,
// and reuses the circle ring of the square-with-hole sketch above.
// ---------------------------------------------------------------------------

use crate::design::PmDcParameter;
use crate::feature::sheet_metal::style::{Style, StylePayload};
use crate::feature::tests::{
    neutral_parameter, raw_parameter, reference, reference_list, segment, test_feature,
    test_header, test_projection_index, test_property,
};
use crate::feature::{
    FeatureInventory, PmDcFeature, PmDcFeatureEnumFamily, PmDcFeatureLabel,
    PmDcFeatureLabelPayload, PmDcFeatureLabelPayloadWire, PmDcFeatureProperty,
    PmDcFeaturePropertyKind, PmDcFeatureReferenceFamily, FEATURE_LABEL_TYPE,
};
use crate::sketch::{PmDcDirection, PmDcDirectionPayload, PmDcSketch, PmDcSketchPayload};
use cadmpeg_ir::features::parameters::{DesignParameter, ParameterValue};
use cadmpeg_ir::scalar::FiniteReal;

fn face_entity(ordinal: u32, definition: SketchGeometryDefinition) -> SketchEntity {
    SketchEntity::new(
        SketchEntityId::mint(format!("inventor:design:sketch-entity#generated-{ordinal}"))
            .expect("entity id"),
        SketchId::mint("inventor:design:sketch#generated-2").expect("sketch id"),
        SketchGeometry::try_from(definition).expect("sketch geometry"),
    )
    .with_native_ref(Some(format!(
        "inventor:pmdc:sketch-entity#generated-{ordinal}"
    )))
}

/// The square-with-hole sketch of the `generated` segment, whose profile
/// table runs the square loop first and the circle loop second.
fn face_square_with_hole() -> (Sketch, Vec<SketchEntity>) {
    let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
    let mut entities = (0..4)
        .map(|side| {
            let (start, end) = (corners[side], corners[(side + 1) % 4]);
            face_entity(
                11 + u32::try_from(side).expect("side fits"),
                SketchGeometryDefinition::Line {
                    start: Point2::new(start.0, start.1),
                    end: Point2::new(end.0, end.1),
                },
            )
        })
        .collect::<Vec<_>>();
    entities.push(face_entity(
        15,
        SketchGeometryDefinition::Circle {
            center: Point2::new(10.0, 10.0),
            radius: Length::new(3.0).expect("radius"),
        },
    ));
    let uses = |range: std::ops::Range<usize>| {
        entities[range]
            .iter()
            .map(|entity| SketchEntityUse {
                entity: entity.id().clone(),
                reversed: false,
            })
            .collect::<Vec<_>>()
    };
    let sketch = Sketch {
        id: SketchId::mint("inventor:design:sketch#generated-2").expect("sketch id"),
        name: None,
        configuration: None,
        visible: None,
        placement: SketchPlacement::try_resolved(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
        .expect("placement"),
        profiles: SketchProfiles::try_from(vec![uses(0..4), uses(4..5)]).expect("profiles"),
        native_ref: Some("inventor:pmdc:sketch#generated-2".into()),
    };
    (sketch, entities)
}

fn face_kernel_link(ordinal: u32, entity_id: u32) -> PmDcKernelEntityLink {
    Located::new(
        PmDcKernelEntityLinkPayload {
            save_version_major: 22,
            header_value: 0,
            header_id: 0,
            selection_source: 0,
            state: 4,
            body: PmDcReference::new(BODY_ORDINAL + 1, true).expect("body reference"),
            entity_id,
            entity_type: NAMING_TYPE,
        },
        RecordTypeId::from_bytes(KERNEL_ENTITY_LINK_TYPE),
        cadmpeg_ir::identity_key!("generated"),
        ordinal,
    )
}

fn face_profile_body() -> ProfileBody {
    ProfileBody {
        segment_token: cadmpeg_ir::identity_key!("generated"),
        record_ordinal: BODY_ORDINAL,
        wires: vec![
            ProfileWire {
                key: 7,
                edges: vec![
                    edge(1, (0.0, 0.0), (20.0, 0.0)),
                    edge(2, (20.0, 0.0), (20.0, 20.0)),
                    edge(3, (20.0, 20.0), (0.0, 20.0)),
                    edge(4, (0.0, 20.0), (0.0, 0.0)),
                ],
            },
            ProfileWire {
                key: 8,
                // The circle runs through two half edges.
                edges: vec![
                    edge(5, (13.0, 10.0), (7.0, 10.0)),
                    edge(5, (7.0, 10.0), (13.0, 10.0)),
                ],
            },
        ],
    }
}

fn face_index<'a>(
    bodies: &'a [ProfileBody],
    links: &'a [PmDcKernelEntityLink],
    entities: &'a [SketchEntity],
) -> ProfileIndex<'a> {
    let mut index = ProfileIndex::new(bodies, links, &[], &[], entities);
    index.curves = (1..=8)
        .map(|id| {
            (
                ("generated", SKETCH_ORDINAL, id),
                Some(format!(
                    "inventor:design:sketch-entity#generated-{}",
                    10 + id
                )),
            )
        })
        .collect::<HashMap<_, _>>();
    index
}

fn face_label_payload(
    owner: u32,
    index: u32,
    participants: &[u32],
    name: &str,
) -> PmDcFeatureLabel {
    Located::new(
        PmDcFeatureLabelPayload::try_from(PmDcFeatureLabelPayloadWire {
            save_version_major: 16,
            header: PmDcLinkedHeader {
                header_value: 0,
                header_id: 0,
                values: [0; 2],
                flags_extension: None,
                owner: reference(owner + 1),
                parent: reference(0),
                next: reference(0),
            },
            index,
            participants: reference_list(participants),
            name: name.to_owned(),
            name_units: None,
            class_id: crate::feature::EXTRUSION_CLASS_ID.into(),
        })
        .expect("face label"),
        RecordTypeId::from_bytes(FEATURE_LABEL_TYPE),
        segment().clone(),
        owner + 1000,
    )
}

fn face_sketch_record() -> PmDcSketch {
    Located::new(
        PmDcSketchPayload {
            save_version_major: 16,
            header: test_header(),
            state: 0,
            count_value: 0,
            entities: reference_list(&[]),
            transform: reference(0),
            direction: reference(0),
            values: [0, 0],
            auxiliary: None,
        },
        RecordTypeId::from_bytes(crate::sketch::SKETCH_TYPE),
        segment().clone(),
        SKETCH_ORDINAL,
    )
}

fn face_direction_record(value: [FiniteReal; 3]) -> PmDcDirection {
    Located::new(
        PmDcDirectionPayload {
            save_version_major: 16,
            header: test_header(),
            entity_flags: 0,
            parameter: FiniteReal::ZERO,
            extension: None,
            direction: value,
        },
        RecordTypeId::try_from("0000000000000000000000000000000d".to_owned())
            .expect("direction type"),
        segment().clone(),
        1,
    )
}

fn face_style() -> Style {
    let payload: StylePayload = serde_json::from_value(serde_json::json!({
        "save_version_major": 16,
        "prefix": "",
        "thickness": {"index": 4, "qualified": true},
        "bend_radius": {"index": 0, "qualified": false},
        "bend_relief_form": {"index": 0, "qualified": false},
        "bend_relief_width": {"index": 0, "qualified": false},
        "bend_relief_depth": {"index": 0, "qualified": false},
        "corner_relief_form": {"index": 0, "qualified": false},
        "corner_relief_size": {"index": 0, "qualified": false},
        "seam_gap": {"index": 0, "qualified": false},
        "minimum_remnant": {"index": 0, "qualified": false},
        "option": {"index": 0, "qualified": false},
        "values": [0, 0, 0],
        "transition_form": {"index": 0, "qualified": false},
        "transition_radius": {"index": 0, "qualified": false},
        "suffix": ""
    }))
    .expect("style payload");
    Located::new(
        payload,
        RecordTypeId::from_bytes(crate::feature::sheet_metal::style::TYPE),
        segment().clone(),
        900,
    )
}

/// The face of an attached plate on the `generated` segment: plate record
/// 100 claims the circle ring through link record 21, sweeps from sketch
/// record 2 against direction record 1 with side record 2, carries its part
/// operation in record 13 and its result collection in record 12, and its
/// label, owned by record 600, names the sketch, the plate, and bend record
/// 200.
struct FaceFixture {
    plate: PmDcFeature,
    bend: PmDcFeature,
    label: PmDcFeatureLabel,
    style: Style,
    properties: Vec<PmDcFeatureProperty>,
    parameter: PmDcParameter,
    neutral_parameter: DesignParameter,
    sketch: PmDcSketch,
    direction: PmDcDirection,
    body: ProfileBody,
    link: PmDcKernelEntityLink,
    neutral_sketch: Sketch,
    entities: Vec<SketchEntity>,
}

fn face_fixture() -> FaceFixture {
    let parameter = raw_parameter(3);
    let (neutral_sketch, entities) = face_square_with_hole();
    FaceFixture {
        plate: test_feature(100, 17, &[(0, 0), (1, 1), (2, 2), (15, 12), (16, 13)]),
        bend: test_feature(200, 11, &[]),
        label: face_label_payload(600, 38, &[3, 101, 201], "Face2"),
        style: face_style(),
        properties: vec![
            // Record 0: the profile selection of the circle ring.
            test_property(
                0,
                PmDcFeaturePropertyKind::ProfileSelection {
                    entity_link: reference(22),
                    value: 0,
                },
            ),
            // Record 2: the stored side, the proven enumeration value 1.
            test_property(
                2,
                PmDcFeaturePropertyKind::Enumeration {
                    family: PmDcFeatureEnumFamily::PlateSide,
                    type_value: 2,
                    value: 1,
                },
            ),
            // Record 12: the result collection, naming surface body record 45.
            test_property(
                12,
                PmDcFeaturePropertyKind::References {
                    family: PmDcFeatureReferenceFamily::ObjectCollection,
                    items: reference_list(&[46]),
                },
            ),
            // Record 45: the surface body.
            test_property(
                45,
                PmDcFeaturePropertyKind::SurfaceBody { body: reference(0) },
            ),
            // Record 13: the part operation of the attached face.
            test_property(
                13,
                PmDcFeaturePropertyKind::Enumeration {
                    family: PmDcFeatureEnumFamily::PartOperation,
                    type_value: 5,
                    value: 3,
                },
            ),
        ],
        neutral_parameter: neutral_parameter(
            &parameter,
            ParameterValue::Length(Length::new(7.0).expect("thickness")),
        ),
        parameter,
        sketch: face_sketch_record(),
        direction: face_direction_record([FiniteReal::ZERO, FiniteReal::ZERO, FiniteReal::ONE]),
        body: face_profile_body(),
        link: face_kernel_link(21, 8),
        neutral_sketch,
        entities,
    }
}

impl FaceFixture {
    fn projection_index(&self) -> crate::feature::ProjectionIndex<'_> {
        let mut projection = test_projection_index(
            &self.properties,
            std::slice::from_ref(&self.parameter),
            std::slice::from_ref(&self.neutral_parameter),
            std::slice::from_ref(&self.sketch),
            std::slice::from_ref(&self.neutral_sketch),
            std::slice::from_ref(&self.direction),
            &[],
            &[],
        );
        projection.profiles = face_index(
            std::slice::from_ref(&self.body),
            std::slice::from_ref(&self.link),
            &self.entities,
        );
        projection
    }

    fn inventory(&self, labels: &[PmDcFeatureLabel]) -> FeatureInventory {
        FeatureInventory {
            features: vec![self.plate.clone(), self.bend.clone()],
            labels: labels.to_vec(),
            sheet_metal_styles: vec![self.style.clone()],
            ..Default::default()
        }
    }
}

#[test]
fn a_face_label_restores_its_plate_as_a_join_extrude() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
    use cadmpeg_ir::features::extents::{
        ExtrudeDirection, ExtrudeExtent, ExtrudeStart, LinearTermination,
    };
    use cadmpeg_ir::features::operation_settings::BooleanOp;
    use cadmpeg_ir::features::profiles::ProfileRef;
    use cadmpeg_ir::features::{FeatureDefinition, FeatureOperation};

    let fixture = face_fixture();
    let labels = [fixture.label.clone()];
    let arena = DecodeArena::new();
    let (ctx, _) =
        DecodeContext::from_root_bytes(&[], &arena, &DecodePolicy::service()).expect("context");
    let index = fixture.projection_index();
    let (feature, result) = crate::feature::project_face_extrusion(
        &ctx,
        &fixture.plate,
        &index,
        &fixture.inventory(&labels),
    )
    .expect("face extrusion")
    .expect("projection");
    assert_eq!(feature.name.as_deref(), Some("Face2"));
    assert_eq!(feature.ordinal, 38);
    assert_eq!(
        feature.native_ref.as_deref(),
        Some("inventor:pmdc:feature-label#generated-1600")
    );
    assert_eq!(feature.id.as_str(), "inventor:design:feature#generated-600");
    assert_eq!(
        result.id.as_str(),
        "inventor:design:feature-result#generated-600"
    );
    assert_eq!(result.output_of, feature.id);
    let FeatureDefinition::Operation(FeatureOperation::Extrude {
        profile,
        direction,
        start,
        extent,
        op,
        solid,
        ..
    }) = feature.evaluation.definition()
    else {
        panic!("the face projects an extrude");
    };
    let ProfileRef::Planar(profile) = profile else {
        panic!("the face profile is planar");
    };
    // The circle ring alone, swept against the sketch normal for one
    // style thickness.
    assert_eq!(
        region_list(Some(profile.clone())),
        [SketchProfileRegion::loops(1, Vec::new()).expect("circle ring")]
    );
    assert!(matches!(
        direction,
        ExtrudeDirection::ReversedProfileNormal {}
    ));
    assert!(matches!(start, ExtrudeStart::ProfilePlane {}));
    assert!(matches!(
        extent,
        ExtrudeExtent::OneSided { side }
            if matches!(
                side.termination,
                LinearTermination::Blind { length } if length.get() == 7.0
            )
    ));
    assert_eq!(op, &BooleanOp::Join);
    assert_eq!(solid, &Some(true));
}

#[test]
fn the_face_form_keeps_the_plate_native_outside_its_exact_shape() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
    use cadmpeg_ir::features::extents::ExtrudeDirection;
    use cadmpeg_ir::features::{FeatureDefinition, FeatureOperation};

    let arena = DecodeArena::new();
    let (ctx, _) =
        DecodeContext::from_root_bytes(&[], &arena, &DecodePolicy::service()).expect("context");
    let project = |fixture: &FaceFixture, labels: &[PmDcFeatureLabel]| {
        let index = fixture.projection_index();
        crate::feature::project_face_extrusion(
            &ctx,
            &fixture.plate,
            &index,
            &fixture.inventory(labels),
        )
    };
    // The forward side sweeps along the stored direction, which is the
    // sketch normal.
    let mut forward = face_fixture();
    forward.properties[1] = test_property(
        2,
        PmDcFeaturePropertyKind::Boolean {
            name: String::new(),
            name_value: 0,
            value: false,
        },
    );
    let forward_labels = [forward.label.clone()];
    let projected = project(&forward, &forward_labels)
        .expect("forward face")
        .expect("projection");
    let FeatureDefinition::Operation(FeatureOperation::Extrude { direction, .. }) =
        projected.0.evaluation.definition()
    else {
        panic!("the face projects an extrude");
    };
    assert!(matches!(direction, ExtrudeDirection::ProfileNormal {}));
    // An oblique stored direction keeps the plate native.
    let mut oblique = face_fixture();
    oblique.direction = face_direction_record([FiniteReal::ONE, FiniteReal::ZERO, FiniteReal::ONE]);
    let oblique_labels = [oblique.label.clone()];
    assert!(project(&oblique, &oblique_labels).is_none());
    // No face label, or a label that does not name the sketch and the
    // paired bend, keeps the plate native.
    let fixture = face_fixture();
    assert!(project(&fixture, &[]).is_none());
    for participants in [&[3, 101][..], &[3, 101, 201, 301][..], &[3, 101, 501][..]] {
        let label = face_label_payload(600, 38, participants, "Face2");
        assert!(project(&fixture, std::slice::from_ref(&label)).is_none());
    }
    // A label owned by the plate itself keeps the plate native.
    let self_owned = face_label_payload(100, 38, &[3, 101, 201], "Face2");
    assert!(project(&fixture, std::slice::from_ref(&self_owned)).is_none());
    // The part operation outside the face value keeps the plate native.
    let mut part_operation = face_fixture();
    part_operation.properties[4] = test_property(
        13,
        PmDcFeaturePropertyKind::Enumeration {
            family: PmDcFeatureEnumFamily::PartOperation,
            type_value: 5,
            value: 2,
        },
    );
    let part_labels = [part_operation.label.clone()];
    assert!(project(&part_operation, &part_labels).is_none());
}

/// Drives the face fixture through the whole feature projection, with the
/// plate's gate slot naming the paired bend. The root label's participants
/// place the plate, and the bend when listed.
fn project_bent_face(
    ctx: &cadmpeg_core::decode::DecodeContext<'_>,
    fixture: &FaceFixture,
    plate: PmDcFeature,
    labels: Vec<PmDcFeatureLabel>,
    root_participants: &[u32],
) -> crate::feature::FeatureProjection {
    let circle = serde_json::from_value::<PmDcSketchEntity>(serde_json::json!({
        "id": "inventor:pmdc:sketch-entity#generated-15",
        "type_id": "3bdf52ced011d0d20008ccbc0663dc09",
        "segment_token": "generated",
        "record_ordinal": 15,
        "save_version_major": 22,
        "header": {
            "header_value": 0,
            "header_id": 0,
            "flags": 0,
            "source_index": 0,
            "next": {"index": 0, "qualified": false},
            "context": {"index": 0, "qualified": false},
        },
        "entity_flags": 0,
        "sketch": {"index": 3, "qualified": true},
        "kind": {
            "form": "circle",
            "points": {
                "marker": 2,
                "metadata": {"values": [2, 0], "width": "u32"},
                "references": [
                    {"index": 0, "qualified": false},
                    {"index": 0, "qualified": false}
                ],
            },
            "auxiliary": [],
            "center": {"index": 16, "qualified": true},
            "radius": 3.0,
            "state": 1,
        },
    }))
    .expect("circle entity");
    let style_link = Located::new(
        PmDcEntityStyleLinkPayload {
            save_version_major: 22,
            header: PmDcLinkedHeader {
                header_value: 0,
                header_id: 0,
                values: [0; 2],
                flags_extension: None,
                owner: reference(16),
                parent: PmDcReference::new(0, false).expect("null reference"),
                next: PmDcReference::new(0, false).expect("null reference"),
            },
            value: 0,
            associative_id: 5,
            entity_type: 2,
        },
        RecordTypeId::from_bytes(ENTITY_STYLE_LINK_TYPE),
        segment().clone(),
        60,
    );
    let inventory = FeatureInventory {
        features: vec![plate, fixture.bend.clone()],
        labels: {
            let mut labels = labels;
            labels.push(crate::feature::tests::test_label(
                0,
                0,
                crate::feature::ClassId::try_from("0".repeat(32)).expect("root class"),
                root_participants,
            ));
            labels
        },
        sheet_metal_styles: vec![fixture.style.clone()],
        properties: fixture.properties.clone(),
        kernel_entity_links: vec![fixture.link.clone()],
        entity_style_links: vec![style_link],
        ..Default::default()
    };
    let root = Located::new(
        crate::design::scope::PmDcModelRootPayload {
            save_version_major: 19,
            header_value: 0,
            header_id: 0,
            next: reference(0),
            flags: 0x40,
            flags_extension: None,
            identifier: "0".repeat(32),
            name: String::new(),
            members: reference_list(&[]),
            values: [0; 15],
            parameter_table: reference(0),
            brep_segment: "PmBRepSegment".into(),
            scale: cadmpeg_ir::scalar::FiniteReal::ZERO,
            terminal_value: 0,
        },
        RecordTypeId::from_bytes(crate::design::scope::MODEL_ROOT_TYPE),
        segment().clone(),
        0,
    );
    let design = crate::design::DesignInventory {
        parameters: vec![fixture.parameter.clone()],
        expressions: Vec::new(),
        units: Vec::new(),
        parameter_tables: Vec::new(),
        model_roots: vec![root],
        brep_segments: vec![crate::design::scope::BrepSegmentName {
            display_name: "PmBRepSegment".into(),
            role: crate::design::scope::BrepSegmentRole::Document,
        }],
        issues: Vec::new(),
        opaque_base_units: std::collections::HashMap::default(),
    };
    let sketch = crate::sketch::SketchInventory {
        sketches: vec![fixture.sketch.clone()],
        entities: vec![circle],
        transforms: Vec::new(),
        directions: vec![fixture.direction.clone()],
        constraints: Vec::new(),
        text_members: Vec::new(),
        issues: Vec::new(),
    };
    crate::feature::project(
        ctx,
        &inventory,
        &design,
        &sketch,
        std::slice::from_ref(&fixture.neutral_parameter),
        &crate::feature::ProjectedSketches {
            sketches: std::slice::from_ref(&fixture.neutral_sketch),
            entities: &fixture.entities,
            profile_bodies: std::slice::from_ref(&fixture.body),
            result_model: None,
        },
    )
    .expect("feature projection")
}

#[test]
fn the_bent_plate_arm_claims_the_face_join_extrude() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
    use cadmpeg_ir::features::extents::ExtrudeDirection;
    use cadmpeg_ir::features::operation_settings::BooleanOp;
    use cadmpeg_ir::features::{FeatureDefinition, FeatureOperation};

    let arena = DecodeArena::new();
    let (ctx, _) =
        DecodeContext::from_root_bytes(&[], &arena, &DecodePolicy::service()).expect("context");
    let fixture = face_fixture();
    // The plate also names the paired bend in the gate slot, the form that
    // kept a face plate native before the fallback ran for every refusal.
    let plate = test_feature(
        100,
        17,
        &[(0, 0), (1, 1), (2, 2), (4, 200), (15, 12), (16, 13)],
    );
    let labels = vec![
        crate::feature::tests::test_label(100, 1, crate::feature::PLATE_CLASS_ID, &[]),
        fixture.label.clone(),
    ];
    let projected = project_bent_face(&ctx, &fixture, plate, labels, &[101]);
    assert_eq!(projected.features.len(), 1);
    let face = &projected.features[0];
    assert_eq!(face.source_tag.as_deref(), Some("sheet_metal_face"));
    assert_eq!(face.name.as_deref(), Some("Face2"));
    // The face stands in the history where its plate record sits; the face
    // label keeps the record and result identities distinct.
    assert_eq!(face.ordinal, 1);
    assert_eq!(face.id.as_str(), "inventor:design:feature#generated-600");
    let FeatureDefinition::Operation(FeatureOperation::Extrude { direction, op, .. }) =
        face.evaluation.definition()
    else {
        panic!("the face projects an extrude");
    };
    assert!(matches!(
        direction,
        ExtrudeDirection::ReversedProfileNormal {}
    ));
    assert_eq!(op, &BooleanOp::Join);
}

#[test]
fn the_bent_plate_arm_without_a_face_label_keeps_the_plate_native() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};

    let arena = DecodeArena::new();
    let (ctx, _) =
        DecodeContext::from_root_bytes(&[], &arena, &DecodePolicy::service()).expect("context");
    let fixture = face_fixture();
    let plate = test_feature(
        100,
        17,
        &[(0, 0), (1, 1), (2, 2), (4, 200), (15, 12), (16, 13)],
    );
    let labels = vec![crate::feature::tests::test_label(
        100,
        1,
        crate::feature::PLATE_CLASS_ID,
        &[],
    )];
    let projected = project_bent_face(&ctx, &fixture, plate, labels, &[101, 201]);
    assert_eq!(
        projected
            .features
            .iter()
            .filter(|feature| feature.source_tag.as_deref() == Some("sheet_metal_face"))
            .count(),
        0
    );
    assert!(projected.features.iter().any(
        |feature| feature.native_ref.as_deref() == Some("inventor:pmdc:feature#generated-100")
    ));
    assert!(projected.plate_losses.iter().any(|loss| {
        loss.message
            .contains("attached-plate check is selection-list")
    }));
}
