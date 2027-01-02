//! A small interface built by hand, and where its objects came to lie.

#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::value::{EnumValue, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::{Fire, Gui, View, INSET};

pub struct World {
    pub model: DataModel,
    pub gui: Gui,
    pub player: InstanceId,
    pub screen: InstanceId,
    pub view: View,
}

pub fn open(_: [f32; 3], _: [f32; 3]) -> Option<f32> {
    None
}

pub fn dim(scale: f32, offset: i32) -> Value {
    Value::UDim(UDim { scale, offset })
}

pub fn dim2(xs: f32, xo: i32, ys: f32, yo: i32) -> Value {
    let x = UDim {
        scale: xs,
        offset: xo,
    };
    let y = UDim {
        scale: ys,
        offset: yo,
    };
    Value::UDim2(UDim2 { x, y })
}

pub fn px(x: i32, y: i32) -> Value {
    dim2(0.0, x, 0.0, y)
}

impl World {
    /// A window of 800 by 658 pixels with one `ScreenGui`, whose room is 800 by 600.
    pub fn new() -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let players = model.create_service("Players").unwrap();
        model.create_service("Workspace").unwrap();
        let player = model.create_unchecked("Player").unwrap();
        model.set_parent(player, Some(players)).unwrap();
        let own = model.create_unchecked("PlayerGui").unwrap();
        model.set_parent(own, Some(player)).unwrap();
        let screen = model.create("ScreenGui").unwrap();
        model.set_parent(screen, Some(own)).unwrap();
        let mut gui = Gui::default();
        gui.attach(&mut model, player);
        World {
            model,
            gui,
            player,
            screen,
            view: View {
                beyond: [0.0; 4],
                size: [800.0, 600.0 + INSET],
                camera: None,
            },
        }
    }

    /// Another `ScreenGui` of the player's.
    pub fn another_screen(&mut self, order: f64) -> InstanceId {
        let own = self.model.parent(self.screen).unwrap().unwrap();
        self.put(own, "ScreenGui", &[("DisplayOrder", Value::Number(order))])
    }

    pub fn put(&mut self, parent: InstanceId, class: &str, set: &[(&str, Value)]) -> InstanceId {
        let id = self.model.create(class).unwrap();
        for (name, value) in set {
            self.set(id, name, value.clone());
        }
        self.model.set_parent(id, Some(parent)).unwrap();
        id
    }

    pub fn set(&mut self, id: InstanceId, name: &str, value: Value) {
        self.model.set(id, name, value).unwrap();
    }

    pub fn item(&self, name: &str, number: u32) -> Value {
        Value::Enum(EnumValue {
            enum_name: name.into(),
            value: number,
        })
    }

    /// Lays out, with every font the words want.
    pub fn refresh(&mut self) {
        loop {
            self.gui.refresh(&mut self.model, &self.view);
            let wanted = self.gui.fonts.take_wanted();
            if wanted.is_empty() {
                return;
            }
            for id in wanted {
                let name = id.rsplit('/').next().unwrap().to_owned();
                let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
                let bytes = std::fs::read(folder.join(name)).unwrap();
                self.gui.fonts.supply(&id, Rc::from(bytes)).unwrap();
            }
        }
    }

    pub fn pair(&self, id: InstanceId, name: &str) -> [f32; 2] {
        match self.model.get(id, name).unwrap() {
            Value::Vector2(pair) => pair,
            other => panic!("{name} is {other:?}"),
        }
    }

    /// Left, top, width, height.
    pub fn lies(&mut self, id: InstanceId) -> [f32; 4] {
        self.refresh();
        let [x, y] = self.pair(id, "AbsolutePosition");
        let [w, h] = self.pair(id, "AbsoluteSize");
        [x, y, w, h].map(|n| (n * 100.0).round() / 100.0)
    }

    pub fn text(&self, id: InstanceId, name: &str) -> String {
        match self.model.get(id, name).unwrap() {
            Value::String(text) => text.to_string(),
            other => panic!("{name} is {other:?}"),
        }
    }

    /// The signals fired, as `Name.Signal`.
    pub fn told(&self, fires: &[Fire]) -> Vec<String> {
        fires
            .iter()
            .map(|fire| format!("{}.{}", self.model.name(fire.target).unwrap(), fire.signal))
            .collect()
    }
}
