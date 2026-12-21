use super::{PhysicsRegistry, config::*, registry::reference};
use crate::ecs::{EntityId, World};
use serde_json::{Value, json};

fn set(physics: &mut PhysicsRegistry, world: &mut World, id: EntityId, kind: &str, data: Value) {
    let data = physics
        .normalize_component(world, id, kind, data)
        .expect("valid physics component");
    assert!(world.set_component(&id, kind, data));
    physics.invalidate();
}
fn transform(world: &mut World, id: EntityId, position: [f32; 3]) {
    assert!(world.set_component(
        &id,
        "core:transform",
        json!({"position":position,"rotation":[0,0,0,1],"scale":[1,1,1]})
    ));
}
fn body(
    physics: &mut PhysicsRegistry,
    world: &mut World,
    position: [f32; 3],
    kind: &str,
) -> EntityId {
    let id = world.create_entity();
    transform(world, id, position);
    set(physics, world, id, BODY, json!({"type":kind}));
    set(
        physics,
        world,
        id,
        COLLIDER,
        json!({"shape":{"type":"box","size":[1,1,1]},"mass":2}),
    );
    id
}
fn command(
    physics: &mut PhysicsRegistry,
    world: &mut World,
    id: EntityId,
    action: &str,
    vector: [f32; 3],
) {
    physics
        .request(
            world,
            json!({"op":"body","entity":reference(id),"action":action,"vector":vector}),
        )
        .expect("body command");
}
fn steps(physics: &mut PhysicsRegistry, world: &mut World, count: u64) {
    for tick in 1..=count {
        physics.begin_tick(tick);
        physics.step(world, 1.0 / 60.0).expect("physics step");
    }
}
fn state(world: &World, id: EntityId) -> Value {
    world.get_component(&id, STATE).expect("body state")
}

#[test]
fn non_fixed_bodies_follow_world_membership_and_type_changes() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let arena = physics.ensure_default(&mut world);
    let other = world.create_entity();
    set(&mut physics, &mut world, other, WORLD, json!({}));
    let foreign = body(&mut physics, &mut world, [7., 2., 0.], "dynamic");
    set(
        &mut physics,
        &mut world,
        foreign,
        BODY,
        json!({"world":reference(other),"type":"dynamic"}),
    );
    let prop = body(&mut physics, &mut world, [0., 2., 0.], "dynamic");
    let lift = body(&mut physics, &mut world, [3., 1., 0.], "kinematicPosition");
    body(&mut physics, &mut world, [0., 0., 0.], "fixed");
    let request = json!({"op":"nonFixedBodies", "world":reference(arena)});
    assert_eq!(
        physics.request(&mut world, request.clone()).expect("query"),
        json!([reference(prop), reference(lift)])
    );
    set(
        &mut physics,
        &mut world,
        prop,
        BODY,
        json!({"type":"fixed"}),
    );
    assert_eq!(
        physics.request(&mut world, request).expect("after change"),
        json!([reference(lift)])
    );
}

#[test]
fn shape_queries_respect_geometry_filters_and_live_body_positions() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let cube = body(&mut physics, &mut world, [0.0, 0.0, 0.0], "dynamic");
    let arena = physics.ensure_default(&mut world);
    let count = world.allocator.len();
    let request = json!({
        "op":"intersectShape", "world":reference(arena),
        "position":[0.7,0,0.7], "shape":{"type":"sphere","radius":0.23}
    });
    let mut cast = request.clone();
    // The AABBs meet but the sphere is clear of the actual corner.
    assert_eq!(
        physics
            .request(&mut world, cast.clone())
            .expect("clear corner"),
        Value::Null
    );
    cast["position"] = json!([0.66, 0, 0.66]);
    let hit = json!({"collider":reference(cube),"body":reference(cube)});
    assert_eq!(
        physics.request(&mut world, cast.clone()).expect("corner"),
        hit
    );
    for (field, value) in [
        ("excludeBody", reference(cube)),
        ("excludeCollider", reference(cube)),
        (
            "flags",
            json!(rapier3d::prelude::QueryFilterFlags::EXCLUDE_DYNAMIC.bits()),
        ),
        ("groups", json!({"memberships":0,"filter":0})),
    ] {
        let mut filtered = cast.clone();
        filtered[field] = value;
        assert_eq!(
            physics
                .request(&mut world, filtered)
                .expect("filtered shape"),
            Value::Null
        );
    }
    let mut bar = request.clone();
    bar["shape"] = json!({"type":"box","size":[2,0.1,0.1]});
    bar["position"] = json!([0, 0, 1.0]);
    assert_eq!(
        physics.request(&mut world, bar.clone()).expect("unrotated"),
        Value::Null
    );
    let half = std::f32::consts::FRAC_1_SQRT_2;
    bar["rotation"] = json!([0, half, 0, half]);
    assert_eq!(
        physics.request(&mut world, bar.clone()).expect("rotated"),
        hit
    );
    bar["rotation"] = json!([0, 0, 0, 0]);
    assert!(physics.request(&mut world, bar).is_err());
    let mut invalid = request;
    invalid["shape"]["radius"] = json!(-0.2);
    assert!(physics.request(&mut world, invalid).is_err());
    command(&mut physics, &mut world, cube, "teleport", [4., 0., 0.]);
    assert_eq!(
        physics
            .request(&mut world, cast.clone())
            .expect("same tick old pose"),
        Value::Null
    );
    cast["position"] = json!([4, 0, 0]);
    assert_eq!(
        physics
            .request(&mut world, cast)
            .expect("same tick new pose"),
        hit
    );
    assert_eq!(world.allocator.len(), count);
    steps(&mut physics, &mut world, 10);
    assert!(
        state(&world, cube)["position"][1]
            .as_f64()
            .expect("falling body")
            < -0.02
    );
}

#[test]
fn gravity_contacts_and_queries_use_full_box_dimensions() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let floor = world.create_entity();
    transform(&mut world, floor, [0.0, -0.5, 0.0]);
    set(
        &mut physics,
        &mut world,
        floor,
        COLLIDER,
        json!({"body":null,"shape":{"type":"box","size":[100,1,100]}}),
    );
    let cube = body(&mut physics, &mut world, [0.0, 5.0, 0.0], "dynamic");
    let default = physics.ensure_default(&mut world);
    let hit=physics.request(&mut world,json!({"op":"castRay","world":reference(default),"origin":[0,10,0],"direction":[0,-4,0],"maxDistance":20})).expect("query");
    assert_eq!(hit["collider"], reference(cube));
    assert!((hit["distance"].as_f64().expect("distance") - 4.5).abs() < 0.001);
    command(&mut physics, &mut world, cube, "teleport", [3.0, 5.0, 0.0]);
    let hit=physics.request(&mut world,json!({"op":"castRay","world":reference(default),"origin":[0,10,0],"direction":[0,-1,0],"maxDistance":20})).expect("query after move");
    assert_eq!(hit["collider"], reference(floor));
    steps(&mut physics, &mut world, 180);
    let position = world.world_transform(&cube).expect("transform").position;
    assert!(
        (position[1] - 0.5).abs() < 0.03,
        "cube should rest on floor: {position:?}"
    );
}

#[test]
fn compounds_are_separate_ecs_colliders_and_stale_references_never_rebind() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let owner = world.create_entity();
    set(
        &mut physics,
        &mut world,
        owner,
        BODY,
        json!({"type":"dynamic"}),
    );
    let a = world.create_entity();
    let b = world.create_entity();
    for (id, x) in [(a, -1.0), (b, 1.0)] {
        set(
            &mut physics,
            &mut world,
            id,
            COLLIDER,
            json!({"body":reference(owner),"shape":{"type":"sphere","radius":0.5},"position":[x,0,0],"mass":3}),
        );
    }
    physics.synchronize(&mut world).expect("sync");
    assert!((state(&world, owner)["mass"].as_f64().expect("mass") - 6.0).abs() < 0.001);
    assert_eq!(world.query(&[COLLIDER]).len(), 2);
    world.remove_component(&owner, BODY);
    physics.invalidate();
    physics.synchronize(&mut world).expect("remove body");
    assert_eq!(
        world.get_component(&a, STATUS).expect("status")["collider"]["active"],
        false
    );
    assert!(world.get_component(&a, COLLIDER).is_some());
    assert!(world.get_component(&owner, STATE).is_none());
    set(
        &mut physics,
        &mut world,
        owner,
        BODY,
        json!({"type":"fixed"}),
    );
    physics.synchronize(&mut world).expect("reactivate");
    assert_eq!(
        world.get_component(&a, STATUS).expect("status")["collider"]["active"],
        true
    );
    world.destroy_entity(owner);
    physics.invalidate();
    let replacement = world.create_entity();
    assert_eq!(replacement.index, owner.index);
    assert_ne!(replacement.generation, owner.generation);
    set(
        &mut physics,
        &mut world,
        replacement,
        BODY,
        json!({"type":"fixed"}),
    );
    physics.synchronize(&mut world).expect("reuse slot");
    assert_eq!(
        world.get_component(&a, STATUS).expect("status")["collider"]["active"],
        false
    );
    assert_eq!(
        world.get_component(&a, COLLIDER).expect("config")["body"],
        reference(owner)
    );
}

#[test]
fn configuration_preserves_velocity_and_sleep_and_low_level_mass_is_applied() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let id = body(&mut physics, &mut world, [0.0, 5.0, 0.0], "dynamic");
    command(
        &mut physics,
        &mut world,
        id,
        "setLinearVelocity",
        [4.0, 2.0, 1.0],
    );
    set(
        &mut physics,
        &mut world,
        id,
        BODY,
        json!({"linearDamping":0.2,"rapier":{"additional_solver_iterations":7,"additional_pgs_iterations":3,"additional_mass":3,"dominance_group":2,"activation":{"time_until_sleep":1.5},"user_data":"340282366920938463463374607431768211455"}}),
    );
    physics.synchronize(&mut world).expect("edit config");
    assert_eq!(state(&world, id)["linearVelocity"], json!([4.0, 2.0, 1.0]));
    assert!((state(&world, id)["mass"].as_f64().expect("mass") - 5.0).abs() < 0.001);
    physics
        .request(
            &mut world,
            json!({"op":"body","entity":reference(id),"action":"sleep"}),
        )
        .expect("sleep");
    let mut data = world.get_component(&id, BODY).expect("body config");
    data["angularDamping"] = json!(0.1);
    set(&mut physics, &mut world, id, BODY, data);
    physics.synchronize(&mut world).expect("sleeping edit");
    assert_eq!(state(&world, id)["sleeping"], true);
    assert!(
        physics
            .normalize_component(&mut world, id, STATE, json!({}))
            .is_err()
    );
    assert!(
        physics
            .normalize_component(&mut world, id, BODY, json!({"rapier":{"typo":true}}))
            .is_err()
    );
    assert!(
        physics
            .normalize_component(&mut world, id, COLLIDER, json!({"mass":2,"density":3}))
            .is_err()
    );
}

#[test]
fn world_settings_are_independent_normalized_and_engine_clock_is_owned() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let custom = world.create_entity();
    set(
        &mut physics,
        &mut world,
        custom,
        WORLD,
        json!({"gravity":[0,0,0],"substeps":3,"rapier":{"integration":{"num_solver_iterations":8,"max_ccd_substeps":4,"contact_softness":{"natural_frequency":40},"friction_model":"Coulomb"}}}),
    );
    let id = world.create_entity();
    transform(&mut world, id, [0.0, 5.0, 0.0]);
    set(
        &mut physics,
        &mut world,
        id,
        BODY,
        json!({"world":reference(custom),"rapier":{"additional_mass":1}}),
    );
    command(
        &mut physics,
        &mut world,
        id,
        "setLinearVelocity",
        [1.0, 0.0, 0.0],
    );
    steps(&mut physics, &mut world, 60);
    let position = world.world_transform(&id).expect("pose").position;
    assert!((position[0] - 1.0).abs() < 0.002);
    assert_eq!(position[1], 5.0);
    let settings = world.get_component(&custom, WORLD).expect("settings");
    assert_eq!(
        settings["rapier"]["integration"]["num_solver_iterations"],
        8
    );
    assert!(settings["rapier"]["integration"]["contact_softness"]["damping_ratio"].is_number());
    assert!(settings["rapier"]["integration"].get("dt").is_none());
    assert!(
        physics
            .normalize_component(
                &mut world,
                custom,
                WORLD,
                json!({"rapier":{"integration":{"dt":0.1}}})
            )
            .is_err()
    );
    assert!(
        physics
            .normalize_component(
                &mut world,
                custom,
                WORLD,
                json!({"rapier":{"integration":{"unknown_knob":2}}})
            )
            .is_err()
    );
    assert!(
        physics
            .normalize_component(&mut world, custom, WORLD, json!({"substeps":0}))
            .is_err()
    );
    set(
        &mut physics,
        &mut world,
        custom,
        WORLD,
        json!({"timeScale":0}),
    );
    steps(&mut physics, &mut world, 10);
    assert_eq!(
        world.world_transform(&id).expect("paused pose").position,
        position
    );
    world.remove_component(&custom, WORLD);
    physics.invalidate();
    physics.synchronize(&mut world).expect("remove world");
    assert_eq!(
        world.get_component(&id, STATUS).expect("status")["body"]["active"],
        false
    );
}

#[test]
fn fixed_joints_hold_for_both_solvers_and_cross_world_joints_are_inactive() {
    for solver in ["impulse", "multibody"] {
        let mut world = World::new();
        let mut physics = PhysicsRegistry::default();
        let a = body(&mut physics, &mut world, [0.0, 5.0, 0.0], "fixed");
        let b = body(&mut physics, &mut world, [2.0, 5.0, 0.0], "dynamic");
        let joint = world.create_entity();
        set(
            &mut physics,
            &mut world,
            joint,
            JOINT,
            json!({"bodyA":reference(a),"bodyB":reference(b),"anchorB":[-2,0,0],"solver":solver,"rapier":{"softness":{"natural_frequency":1000,"damping_ratio":1}}}),
        );
        command(
            &mut physics,
            &mut world,
            b,
            "applyImpulse",
            [0.0, -20.0, 0.0],
        );
        steps(&mut physics, &mut world, 90);
        assert_eq!(
            world.get_component(&joint, STATUS).expect("joint status")["joint"]["active"],
            true
        );
        let y = world.world_transform(&b).expect("held pose").position[1];
        assert!((y - 5.0).abs() < 0.05, "{solver} joint drifted: {y}");
        let other = world.create_entity();
        set(&mut physics, &mut world, other, WORLD, json!({}));
        set(
            &mut physics,
            &mut world,
            b,
            BODY,
            json!({"world":reference(other)}),
        );
        physics.synchronize(&mut world).expect("cross world");
        assert_eq!(
            world.get_component(&joint, STATUS).expect("joint status")["joint"]["active"],
            false
        );
        assert!(world.get_component(&joint, JOINT).is_some());
    }
}

#[test]
fn revolute_limits_motors_and_generic_axes_are_native_settings() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let a = body(&mut physics, &mut world, [0.0, 5.0, 0.0], "fixed");
    let b = body(&mut physics, &mut world, [0.0, 3.0, 0.0], "dynamic");
    let joint = world.create_entity();
    set(
        &mut physics,
        &mut world,
        joint,
        JOINT,
        json!({"type":"revolute","bodyA":reference(a),"bodyB":reference(b),"anchorB":[0,2,0],"axisA":[0,0,1],"axisB":[0,0,1],"limits":{"min":-0.5,"max":0.5},"motor":{"targetVelocity":1,"damping":10,"maxForce":30},"rapier":{"coupled_axes":[],"user_data":"42"}}),
    );
    steps(&mut physics, &mut world, 120);
    let pose = world.world_transform(&b).expect("motor pose");
    assert!(pose.rotation[2].abs() > 0.01, "motor should rotate body");
    assert!(
        pose.rotation[2].abs() < 0.3,
        "hinge must respect angular limit: {:?}",
        pose.rotation
    );
    assert!(physics.normalize_component(&mut world,joint,JOINT,json!({"type":"generic","bodyA":reference(a),"bodyB":reference(b),"rapier":{"locked_axes":["linearX","linearY","linearZ"],"limits":{"angularZ":{"min":-1,"max":1}},"motors":{"angularX":{"targetVelocity":0.3,"damping":1}}}})).is_ok());
}

#[test]
fn physics_writes_parented_bodies_back_in_local_space() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let parent = world.create_entity();
    world.set_component(
        &parent,
        "core:transform",
        json!({"position":[10,2,0],"rotation":[0,0.70710677,0,0.70710677],"scale":[2,2,2]}),
    );
    let child = body(&mut physics, &mut world, [1.0, 3.0, 0.0], "dynamic");
    assert!(world.set_parent(child, Some(parent)));
    physics.synchronize(&mut world).expect("sync parent");
    let before = world.world_transform(&child).expect("before").position;
    steps(&mut physics, &mut world, 30);
    let after = world.world_transform(&child).expect("after").position;
    assert!((before[0] - after[0]).abs() < 0.002);
    assert!((before[2] - after[2]).abs() < 0.002);
    assert!(after[1] < before[1] - 1.0);
    assert!(world.transforms[&child.index].position[1] < 3.0);
    assert_eq!(
        world.get_component(&child, BODY).expect("config")["world"],
        reference(physics.ensure_default(&mut world))
    );
}

#[test]
fn sensors_report_events_and_axis_velocity_preserves_gravity() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let sensor = world.create_entity();
    set(
        &mut physics,
        &mut world,
        sensor,
        COLLIDER,
        json!({"body":null,"shape":{"type":"sphere","radius":2},"sensor":true,"events":["collision"]}),
    );
    let dynamic = body(&mut physics, &mut world, [0.0, 0.0, 0.0], "dynamic");
    command(
        &mut physics,
        &mut world,
        dynamic,
        "setLinearVelocity",
        [0.0, -3.0, 0.0],
    );
    physics.request(&mut world,json!({"op":"body","entity":reference(dynamic),"action":"setLinearVelocity","vector":[2,0,1],"axes":["x","z"]})).expect("masked velocity");
    assert_eq!(
        state(&world, dynamic)["linearVelocity"],
        json!([2.0, -3.0, 1.0])
    );
    steps(&mut physics, &mut world, 1);
    let events = physics.take_events();
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "started" && event["sensor"] == true)
    );
    assert!(
        state(&world, dynamic)["linearVelocity"][1]
            .as_f64()
            .expect("vertical velocity")
            < -3.0
    );
}

#[test]
fn a_dynamic_capsule_can_push_a_cube_by_walking() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let floor = world.create_entity();
    transform(&mut world, floor, [0.0, -0.5, 0.0]);
    set(
        &mut physics,
        &mut world,
        floor,
        COLLIDER,
        json!({"body":null,"shape":{"type":"box","size":[100,1,100]},"friction":0.7}),
    );
    let player = world.create_entity();
    transform(&mut world, player, [0.0, 1.0, -3.0]);
    set(
        &mut physics,
        &mut world,
        player,
        BODY,
        json!({"ccd":true,"lockedAxes":["rotationX","rotationY","rotationZ"]}),
    );
    set(
        &mut physics,
        &mut world,
        player,
        COLLIDER,
        json!({"shape":{"type":"capsule","radius":0.4,"height":2},"mass":75,"friction":0}),
    );
    let cube = body(&mut physics, &mut world, [0.0, 0.5, 0.0], "dynamic");
    for tick in 1..=150 {
        physics.begin_tick(tick);
        physics.request(&mut world,json!({"op":"body","entity":reference(player),"action":"setLinearVelocity","vector":[0,0,3],"axes":["x","z"]})).expect("walk");
        physics.step(&mut world, 1.0 / 60.0).expect("step");
    }
    let position = world.world_transform(&cube).expect("cube pose").position;
    assert!(
        position[2] > 3.0,
        "walking capsule must push cube: {position:?}"
    );
}

#[test]
fn identical_commands_produce_identical_solver_states() {
    fn run(queries: bool) -> Vec<Value> {
        let mut world = World::new();
        let mut physics = PhysicsRegistry::default();
        let floor = world.create_entity();
        transform(&mut world, floor, [0.0, -0.5, 0.0]);
        set(
            &mut physics,
            &mut world,
            floor,
            COLLIDER,
            json!({"body":null,"shape":{"type":"box","size":[30,1,30]}}),
        );
        let mut ids = Vec::new();
        for index in 0..12 {
            ids.push(body(
                &mut physics,
                &mut world,
                [
                    (index % 3) as f32 * 0.9,
                    1.0 + (index / 3) as f32 * 1.1,
                    0.0,
                ],
                "dynamic",
            ));
        }
        let arena = physics.ensure_default(&mut world);
        for tick in 1..=180 {
            physics.begin_tick(tick);
            if queries {
                physics.request(&mut world,json!({"op":"castRay","world":reference(arena),"origin":[0,10,0],"direction":[0,-1,0],"maxDistance":20})).expect("read-only query");
            }
            physics.step(&mut world, 1.0 / 60.0).expect("step");
        }
        ids.into_iter().map(|id| state(&world, id)).collect()
    }
    let baseline = run(false);
    assert_eq!(baseline, run(false));
    assert_eq!(
        baseline,
        run(true),
        "queries must not alter the solver's future state"
    );
}

#[test]
fn world_migration_keeps_motion_even_when_the_old_world_is_removed() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let a = world.create_entity();
    let b = world.create_entity();
    for id in [a, b] {
        set(
            &mut physics,
            &mut world,
            id,
            WORLD,
            json!({"gravity":[0,0,0]}),
        );
    }
    let id = world.create_entity();
    set(
        &mut physics,
        &mut world,
        id,
        BODY,
        json!({"world":reference(a)}),
    );
    set(
        &mut physics,
        &mut world,
        id,
        COLLIDER,
        json!({"shape":{"type":"sphere","radius":1},"mass":2}),
    );
    command(
        &mut physics,
        &mut world,
        id,
        "setLinearVelocity",
        [4.0, 2.0, 1.0],
    );
    set(
        &mut physics,
        &mut world,
        id,
        BODY,
        json!({"world":reference(b)}),
    );
    world.remove_component(&a, WORLD);
    physics.invalidate();
    physics.synchronize(&mut world).expect("migrate");
    assert_eq!(state(&world, id)["world"], reference(b));
    assert_eq!(state(&world, id)["linearVelocity"], json!([4.0, 2.0, 1.0]));
    assert!((state(&world, id)["mass"].as_f64().expect("mass") - 2.0).abs() < 0.001);
    steps(&mut physics, &mut world, 60);
    assert!((world.world_transform(&id).expect("pose").position[0] - 4.0).abs() < 0.002);
}

#[test]
fn kinematic_targets_are_distributed_across_world_substeps() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let id = body(
        &mut physics,
        &mut world,
        [0.0, 5.0, 0.0],
        "kinematicPosition",
    );
    let arena = physics.ensure_default(&mut world);
    set(
        &mut physics,
        &mut world,
        arena,
        WORLD,
        json!({"substeps":4}),
    );
    physics.request(&mut world,json!({"op":"body","entity":reference(id),"action":"setKinematicTarget","vector":[1,5,0]})).expect("kinematic target");
    steps(&mut physics, &mut world, 1);
    let state = state(&world, id);
    assert!((state["position"][0].as_f64().expect("position") - 1.0).abs() < 0.001);
    assert!((state["linearVelocity"][0].as_f64().expect("velocity") - 60.0).abs() < 0.02);
}

#[test]
fn inactive_parented_bodies_reactivate_when_the_parent_scale_is_fixed() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let parent = world.create_entity();
    world.set_component(
        &parent,
        "core:transform",
        json!({"position":[0,0,0],"rotation":[0,0,0,1],"scale":[0,0,0]}),
    );
    let child = body(&mut physics, &mut world, [0.0, 5.0, 0.0], "dynamic");
    world.set_parent(child, Some(parent));
    physics.synchronize(&mut world).expect("invalid parent");
    assert_eq!(
        world.get_component(&child, STATUS).expect("status")["body"]["active"],
        false
    );
    physics.component_changed(&world, parent, "core:transform");
    transform(&mut world, parent, [0.0, 0.0, 0.0]);
    physics.synchronize(&mut world).expect("fixed parent");
    assert_eq!(
        world.get_component(&child, STATUS).expect("status")["body"]["active"],
        true
    );
}

#[test]
fn recursive_scene_destruction_clears_derived_state_before_slots_are_reused() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let root = world.create_entity();
    let child = body(&mut physics, &mut world, [0.0, 2.0, 0.0], "dynamic");
    world.set_parent(child, Some(root));
    physics.synchronize(&mut world).expect("sync");
    assert!(world.get_component(&child, STATE).is_some());
    physics.entity_destroyed(&world, root);
    assert!(world.destroy_entity(root));
    for _ in 0..2 {
        let replacement = world.create_entity();
        assert!(
            world.get_component(&replacement, STATE).is_none(),
            "new entities cannot inherit destroyed children's native state"
        );
    }
    physics.step(&mut world, 1.0 / 60.0).expect("cleanup");
}

#[test]
fn destroying_a_scene_parent_of_a_world_deactivates_external_dependents() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let room = world.create_entity();
    let arena = world.create_entity();
    world.set_parent(arena, Some(room));
    set(&mut physics, &mut world, arena, WORLD, json!({}));
    let external = world.create_entity();
    set(
        &mut physics,
        &mut world,
        external,
        BODY,
        json!({"world":reference(arena)}),
    );
    set(
        &mut physics,
        &mut world,
        external,
        COLLIDER,
        json!({"shape":{"type":"sphere","radius":1}}),
    );
    physics.synchronize(&mut world).expect("sync");
    physics.entity_destroyed(&world, room);
    assert!(world.destroy_entity(room));
    physics
        .step(&mut world, 1.0 / 60.0)
        .expect("cleanup missing world");
    assert!(world.is_alive(&external));
    assert!(world.get_component(&external, BODY).is_some());
    assert!(world.get_component(&external, STATE).is_none());
    assert_eq!(
        world.get_component(&external, STATUS).expect("status")["body"]["active"],
        false
    );
}

#[test]
fn disabled_hierarchies_stop_physics_and_reenable_from_the_preserved_pose() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let parent = world.create_entity();
    let cube = body(&mut physics, &mut world, [0.0, 5.0, 0.0], "dynamic");
    world.set_parent(cube, Some(parent));
    steps(&mut physics, &mut world, 1);
    let pose = world.get_component(&cube, "core:transform").expect("pose");
    world.set_enabled(&parent, false);
    physics.invalidate();
    steps(&mut physics, &mut world, 20);
    assert_eq!(
        world.get_component(&cube, "core:transform"),
        Some(pose.clone())
    );
    assert!(world.get_component(&cube, STATE).is_none());
    world.set_enabled(&parent, true);
    physics.invalidate();
    steps(&mut physics, &mut world, 20);
    assert!(
        state(&world, cube)["position"][1].as_f64().expect("y")
            < pose["position"][1].as_f64().expect("saved y")
    );
}

#[test]
fn light_only_hierarchy_changes_keep_solver_registry_but_disabled_bodies_reactivate() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let group = world.create_entity();
    let lamp = world.create_entity();
    world.set_component(&lamp, "core:point_light", json!({}));
    world.set_parent(lamp, Some(group));
    let player = body(&mut physics, &mut world, [1., 1., 0.], "dynamic");
    physics.synchronize(&mut world).expect("sync");
    let status = world.custom[STATUS].clone();
    for enabled in [false, true] {
        world.set_enabled(&group, enabled);
        physics.hierarchy_changed(&world, group);
        physics.synchronize(&mut world).expect("visual only");
        assert!(std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
    }
    world.set_parent(player, Some(group));
    physics.hierarchy_changed(&world, player);
    physics.synchronize(&mut world).expect("parent");
    for enabled in [false, true] {
        world.set_enabled(&group, enabled);
        physics.hierarchy_changed(&world, group);
        physics.synchronize(&mut world).expect("synchronize body");
        assert_eq!(world.get_component(&player, STATE).is_some(), enabled);
    }
}

#[test]
fn attached_resize_preserves_velocity_updates_raycast_and_mass_without_full_sync() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let player = body(&mut physics, &mut world, [3., 2., 0.], "dynamic");
    let arena = physics.ensure_default(&mut world);
    command(
        &mut physics,
        &mut world,
        player,
        "setLinearVelocity",
        [1., 0., -2.],
    );
    let status = world.custom[STATUS].clone();
    for (height, mass) in [(1.79, 75.), (1.16, 63.), (1.79, 75.)] {
        let config=physics.normalize_component(&mut world,player,COLLIDER,
            json!({"position":[0.,height/2.,0.],"shape":{"type":"capsule","height":height,"radius":0.28},"mass":mass})).expect("capsule");
        physics.component_changed(&world, player, COLLIDER);
        assert!(world.set_component(&player, COLLIDER, config));
        let hit=physics.request(&mut world,json!({"op":"castRay","world":reference(arena),"origin":[3,6,0],"direction":[0,-1,0],"maxDistance":10})).expect("cast");
        assert_eq!(hit["collider"], reference(player));
        assert!(
            (hit["distance"].as_f64().expect("distance") - (4. - height)).abs() < 0.001,
            "{hit}"
        );
        let player_state = state(&world, player);
        assert!((player_state["mass"].as_f64().expect("mass") - mass).abs() < 0.001);
        assert_eq!(player_state["linearVelocity"], json!([1., 0., -2.]));
        assert!(std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
    }
    physics.component_changed(&world, player, COLLIDER);
    assert!(world.remove_component(&player, COLLIDER));
    physics.synchronize(&mut world).expect("structural change");
    assert!(!std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
}

fn edit(physics: &mut PhysicsRegistry, world: &mut World, id: EntityId, kind: &str, data: Value) {
    let data = physics
        .normalize_component(world, id, kind, data)
        .expect("valid edit");
    physics.component_changed(world, id, kind);
    assert!(world.set_component(&id, kind, data));
}

#[test]
fn body_and_attached_shape_edits_keep_forces_and_update_only_their_own_state() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let actor = body(&mut physics, &mut world, [0., 4., 0.], "dynamic");
    let other = body(&mut physics, &mut world, [20., 4., 0.], "dynamic");
    command(
        &mut physics,
        &mut world,
        actor,
        "setLinearVelocity",
        [0., 0., -2.],
    );
    command(&mut physics, &mut world, actor, "addForce", [4., 0., 0.]);
    let status = world.custom[STATUS].clone();
    let initial = state(&world, other);
    edit(
        &mut physics,
        &mut world,
        actor,
        COLLIDER,
        json!({"shape":{"type":"sphere","radius":0.5},"mass":3}),
    );
    edit(
        &mut physics,
        &mut world,
        actor,
        BODY,
        json!({"gravityScale":0.5,"linearDamping":0.1}),
    );
    edit(
        &mut physics,
        &mut world,
        actor,
        BODY,
        json!({"gravityScale":0,"ccd":true,"rapier":{"additional_mass":1}}),
    );
    let result = physics
        .request(&mut world, json!({"op":"state","entity":reference(actor)}))
        .expect("state after edits");
    assert_eq!(result["mass"], json!(4.0));
    assert_eq!(result["linearVelocity"], json!([0., 0., -2.]));
    assert_eq!(initial, state(&world, other));
    assert!(std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
    steps(&mut physics, &mut world, 4);
    let velocity = state(&world, actor)["linearVelocity"].clone();
    assert!(velocity[0].as_f64().expect("force") > 0.05);
    assert_eq!(velocity[1], json!(0.0));
    assert!(
        state(&world, other)["linearVelocity"][1]
            .as_f64()
            .expect("gravity")
            < -0.5
    );
    edit(
        &mut physics,
        &mut world,
        actor,
        BODY,
        json!({"gravityScale":1}),
    );
    steps(&mut physics, &mut world, 1);
    assert_eq!(state(&world, actor)["mass"], json!(3.0));
    assert!(
        state(&world, actor)["linearVelocity"][1]
            .as_f64()
            .expect("restored gravity")
            < -0.1
    );
    assert!(std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
}

#[test]
fn moving_scene_parents_updates_body_and_standalone_queries_without_rebuilding() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let arena = physics.ensure_default(&mut world);
    let group = world.create_entity();
    let branch = world.create_entity();
    transform(&mut world, group, [0., 0., 0.]);
    transform(&mut world, branch, [1., 0., 0.]);
    world.set_parent(branch, Some(group));
    let actor = body(&mut physics, &mut world, [2., 2., 0.], "dynamic");
    world.set_parent(actor, Some(branch));
    let seat = world.create_entity();
    transform(&mut world, seat, [6., 1., 0.]);
    world.set_parent(seat, Some(group));
    set(
        &mut physics,
        &mut world,
        seat,
        COLLIDER,
        json!({"body":null,"position":[1.,0.,0.],"shape":{"type":"box","size":[1,1,1]}}),
    );
    command(
        &mut physics,
        &mut world,
        actor,
        "setLinearVelocity",
        [1., 0., -2.],
    );
    let status = world.custom[STATUS].clone();
    let ray = |physics: &mut PhysicsRegistry, world: &mut World, x: f32| {
        physics.request(world, json!({"op":"castRay","world":reference(arena),"origin":[x,6,0],"direction":[0,-1,0],"maxDistance":10})).expect("cast")
    };
    assert_eq!(
        ray(&mut physics, &mut world, 3.)["collider"],
        reference(actor)
    );
    assert_eq!(
        ray(&mut physics, &mut world, 7.)["collider"],
        reference(seat)
    );
    for (id, x) in [(group, 5.), (branch, 3.), (group, 10.)] {
        physics.component_changed(&world, id, "core:transform");
        transform(&mut world, id, [x, 0., 0.]);
    }
    assert!(ray(&mut physics, &mut world, 3.).is_null());
    assert!(ray(&mut physics, &mut world, 7.).is_null());
    assert_eq!(
        ray(&mut physics, &mut world, 15.)["collider"],
        reference(actor)
    );
    assert_eq!(
        ray(&mut physics, &mut world, 17.)["collider"],
        reference(seat)
    );
    assert_eq!(state(&world, actor)["position"], json!([15., 2., 0.]));
    assert_eq!(state(&world, actor)["linearVelocity"], json!([1., 0., -2.]));
    assert!(std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));

    // A structural collider edit must also replace the cached local offset.
    edit(
        &mut physics,
        &mut world,
        seat,
        COLLIDER,
        json!({"body":null,"position":[-1.,0.,0.],"shape":{"type":"box","size":[1,1,1]}}),
    );
    physics.synchronize(&mut world).expect("offset");
    let status = world.custom[STATUS].clone();
    physics.component_changed(&world, seat, "core:transform");
    transform(&mut world, seat, [12., 1., 0.]);
    assert_eq!(
        ray(&mut physics, &mut world, 21.)["collider"],
        reference(seat)
    );
    assert!(std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
}

#[test]
fn invalidating_a_live_body_pose_reconciles_status_and_recreates_a_removed_transform() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let parent = world.create_entity();
    transform(&mut world, parent, [0., 0., 0.]);
    let child = body(&mut physics, &mut world, [0., 5., 0.], "dynamic");
    world.set_parent(child, Some(parent));
    physics.synchronize(&mut world).expect("sync");
    physics.component_changed(&world, parent, "core:transform");
    world.set_component(
        &parent,
        "core:transform",
        json!({"position":[0,0,0],"rotation":[0,0,0,1],"scale":[0,0,0]}),
    );
    physics.synchronize(&mut world).expect("zero scale");
    assert_eq!(
        world.get_component(&child, STATUS).expect("status")["body"]["active"],
        false
    );
    assert!(world.get_component(&child, STATE).is_none());
    physics.component_changed(&world, parent, "core:transform");
    transform(&mut world, parent, [2., 0., 0.]);
    physics.synchronize(&mut world).expect("restored scale");
    assert_eq!(state(&world, child)["position"], json!([2., 5., 0.]));
    physics.component_changed(&world, child, "core:transform");
    assert!(world.remove_component(&child, "core:transform"));
    physics.synchronize(&mut world).expect("recreate transform");
    assert_eq!(state(&world, child)["position"], json!([2., 0., 0.]));
}

#[test]
fn body_membership_changes_fall_back_to_world_reconciliation() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let actor = body(&mut physics, &mut world, [0., 4., 0.], "dynamic");
    let second = world.create_entity();
    set(
        &mut physics,
        &mut world,
        second,
        WORLD,
        json!({"gravity":[0.,0.,0.]}),
    );
    physics.synchronize(&mut world).expect("initial");
    for data in [
        json!({"world":reference(second)}),
        json!({"world":reference(second),"enabled":false}),
        json!({"world":reference(second),"enabled":true}),
        json!({"world":reference(second),"type":"fixed"}),
    ] {
        let status = world.custom[STATUS].clone();
        edit(&mut physics, &mut world, actor, BODY, data);
        physics.synchronize(&mut world).expect("structural change");
        assert_eq!(state(&world, actor)["world"], reference(second));
        assert!(!std::sync::Arc::ptr_eq(&status, &world.custom[STATUS]));
    }
    physics.component_changed(&world, actor, BODY);
    assert!(world.remove_component(&actor, BODY));
    physics.synchronize(&mut world).expect("remove");
    assert!(world.get_component(&actor, STATE).is_none());
}

#[test]
fn unchanged_bodies_keep_fresh_states_and_rebase_under_a_teleported_parent() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let parent = body(&mut physics, &mut world, [2., 0., 0.], "fixed");
    let group = world.create_entity();
    transform(&mut world, group, [1., 0., 0.]);
    let child = body(&mut physics, &mut world, [4., 0., 0.], "fixed");
    assert!(world.set_parent(group, Some(parent)));
    assert!(world.set_parent(child, Some(group)));
    steps(&mut physics, &mut world, 3);
    assert_eq!(world.rigid_body_states[&child.index].tick_number, 3);
    assert_eq!(
        world.world_transform(&child).expect("world").position,
        [7., 0., 0.]
    );

    // The child's solver pose is unchanged. Its local transform still has to compensate.
    command(&mut physics, &mut world, parent, "teleport", [5., 0., 0.]);
    assert_eq!(world.transforms[&child.index].position, [1., 0., 0.]);
    assert_eq!(
        world.world_transform(&child).expect("world").position,
        [7., 0., 0.]
    );
    command(&mut physics, &mut world, parent, "teleport", [2., 0., 0.]);
    assert_eq!(world.transforms[&child.index].position, [4., 0., 0.]);

    // An authored parent edit moves its physical descendants on the next sync.
    transform(&mut world, group, [3., 0., 0.]);
    physics.component_changed(&world, group, "core:transform");
    steps(&mut physics, &mut world, 2);
    assert_eq!(world.rigid_body_states[&child.index].position, [9., 0., 0.]);
    assert_eq!(world.transforms[&child.index].position, [4., 0., 0.]);
    assert!(world.set_parent(child, None));
    physics.invalidate();
    steps(&mut physics, &mut world, 2);
    assert_eq!(world.rigid_body_states[&child.index].position, [4., 0., 0.]);
    world.destroy_entity(child);
    physics.invalidate();
    steps(&mut physics, &mut world, 1);
    assert!(!world.rigid_body_states.contains_key(&child.index));
}

#[test]
fn queries_keep_sparse_collider_handles_in_small_worlds() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let arena = physics.ensure_default(&mut world);
    let ray = |physics: &mut PhysicsRegistry, world: &mut World, x: f32| {
        physics
            .request(
                world,
                json!({"op":"castRay","world":reference(arena),"origin":[x,4,0],
                    "direction":[0,-1,0],"maxDistance":8}),
            )
            .expect("query after removal")
    };
    let ids = (0..5)
        .map(|i| body(&mut physics, &mut world, [i as f32 * 2., 0., 0.], "fixed"))
        .collect::<Vec<_>>();
    assert_eq!(
        ray(&mut physics, &mut world, 0.)["collider"],
        reference(ids[0])
    );
    for (n, &id) in ids.iter().enumerate() {
        assert!(world.destroy_entity(id));
        physics.invalidate();
        for (i, &other) in ids.iter().enumerate() {
            let hit = ray(&mut physics, &mut world, i as f32 * 2.);
            if i <= n {
                assert!(hit.is_null());
            } else {
                assert_eq!(hit["collider"], reference(other));
            }
        }
    }
}

#[test]
fn queries_follow_solver_movement_without_refreshing_static_geometry() {
    let mut world = World::new();
    let mut physics = PhysicsRegistry::default();
    let arena = physics.ensure_default(&mut world);
    let at = |physics: &mut PhysicsRegistry, world: &mut World, x: f32| {
        physics.request(world, json!({"op":"castRay","world":reference(arena),"origin":[x,9,0],"direction":[0,-1,0],"maxDistance":12})).expect("ray after motion")
    };
    let floor = body(&mut physics, &mut world, [0., 0., 0.], "fixed");
    let lift = body(&mut physics, &mut world, [0., 4., 0.], "kinematicPosition");
    let hidden = body(&mut physics, &mut world, [0., 7., 0.], "kinematicPosition");
    set(
        &mut physics,
        &mut world,
        hidden,
        COLLIDER,
        json!({"enabled":false, "shape":{"type":"box","size":[1,1,1]}}),
    );
    steps(&mut physics, &mut world, 1);
    assert_eq!(
        at(&mut physics, &mut world, 0.)["collider"],
        reference(lift)
    );
    for tick in 2..40 {
        let x = if tick % 2 == 0 {
            tick as f32
        } else {
            -(tick as f32)
        };
        command(
            &mut physics,
            &mut world,
            lift,
            "setKinematicTarget",
            [x, 4., 0.],
        );
        command(
            &mut physics,
            &mut world,
            hidden,
            "setKinematicTarget",
            [x, 7., 0.],
        );
        physics.begin_tick(tick);
        physics.step(&mut world, 1. / 60.).expect("move lift");
        assert_eq!(
            at(&mut physics, &mut world, 0.)["collider"],
            reference(floor)
        );
        assert_eq!(at(&mut physics, &mut world, x)["collider"], reference(lift));
    }
    command(&mut physics, &mut world, lift, "teleport", [0., 5., 0.]);
    assert_eq!(
        at(&mut physics, &mut world, 0.)["collider"],
        reference(lift)
    );
    assert!(at(&mut physics, &mut world, -39.).is_null());
}
