//! What a client finds of the server's parts: their groups, their touches, and what a
//! query on it sees.

mod support;

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};
use placewright_replication::{ClientView, Mirror, Replicator, ToClient};
use placewright_testkit::world::{floor, World};
use placewright_testkit::STEP;
use placewright_transport::{decode, encode};
use support::run;

/// A server and one client, each with its own scripts and physics.
struct Sides {
    server: World,
    client: World,
    replicator: Replicator,
    view: ClientView,
    mirror: Mirror,
}

impl Sides {
    fn new() -> Sides {
        let classes = Rc::new(placewright_classdata::class_db());
        let mut model = DataModel::new(Rc::clone(&classes));
        floor(&mut model, "Floor");
        let replicator = Replicator::attach(&mut model);
        let server = World::over(model);
        placewright_simulation::attach(&server.runtime, |_, _| true);
        let client = World::over(DataModel::new(classes));
        let nobody = |_: &DataModel, _: InstanceId| false;
        client.runtime.follow_server();
        placewright_simulation::attach_client(&client.runtime, nobody, Rc::default());
        let mut sides = Sides {
            server,
            client,
            replicator,
            view: ClientView::new(),
            mirror: Mirror::new(),
        };
        sides.steps(2);
        sides
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.server.runtime.step(STEP);
            {
                let mut model = self.server.model.borrow_mut();
                self.replicator.gather(&mut model, [&mut self.view]);
                let changes = self.replicator.changes(&model, &mut self.view);
                let mut client = self.client.model.borrow_mut();
                for message in ToClient::batches(changes) {
                    let bytes = encode(&message).unwrap();
                    let ToClient::Changes { changes, .. } = decode(&bytes).unwrap() else {
                        panic!("only changes are told");
                    };
                    for change in changes {
                        self.mirror.apply(&mut client, change).unwrap();
                    }
                }
            }
            self.client.runtime.step(STEP);
        }
        self.server.no_errors();
        self.client.no_errors();
    }
}

#[test]
fn a_client_sees_groups_and_touches_of_the_servers_parts() {
    let mut sides = Sides::new();
    run(
        &sides.server,
        r#"
        local groups = game:GetService("PhysicsService")
        groups:RegisterCollisionGroup("Glass")
        groups:RegisterCollisionGroup("Shots")
        groups:CollisionGroupSetCollidable("Glass", "Shots", false)
        part { Name = "Pane", Anchored = true, CollisionGroup = "Glass", Position = Vector3.new(40, 5, 0) }
        part { Name = "Ball", Position = Vector3.new(0, 12, 0) }
        workspace.Floor.Touched:Connect(function() end)
        "#,
        0,
    );
    sides.steps(3);
    run(
        &sides.client,
        r#"
        local groups = game:GetService("PhysicsService")
        check("told of", groups:CollisionGroupsAreCollidable("Glass", "Shots"), false)
        check("not the client's to change", pcall(groups.RegisterCollisionGroup, groups, "Mine"), false)
        local params = RaycastParams.new()
        params.CollisionGroup = "Shots"
        local from, way = Vector3.new(30, 5, 0), Vector3.new(20, 0, 0)
        check("through the pane", workspace:Raycast(from, way, params), nil)
        check("and not", workspace:Raycast(from, way).Instance.Name, "Pane")
        workspace.Ball.Touched:Connect(function(other) print("touched", other.Name) end)
        -- A client has no say in how a part of its server's moves.
        workspace.Ball:ApplyImpulse(Vector3.new(0, 1e6, 0))
        "#,
        0,
    );
    sides.steps(90);
    assert_eq!(sides.client.printed().first().unwrap(), "touched Floor");
    // The server listens to the floor, and says so on every side.
    run(
        &sides.client,
        r#"check("the server's stays", workspace.Floor:FindFirstChildOfClass("TouchTransmitter") ~= nil, true)"#,
        0,
    );
}
