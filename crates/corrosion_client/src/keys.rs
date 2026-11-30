//! Rebindable key actions.

use bevy::prelude::*;

use crate::settings::ClientSettings;

/// Gameplay actions that can be rebound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Sprint,
    Crouch,
    Interact,
    Inventory,
    Reload,
    Drop,
    Map,
}

impl Action {
    pub const ALL: [Action; 12] = [
        Action::Forward,
        Action::Back,
        Action::Left,
        Action::Right,
        Action::Jump,
        Action::Sprint,
        Action::Crouch,
        Action::Interact,
        Action::Inventory,
        Action::Reload,
        Action::Drop,
        Action::Map,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Action::Forward => "forward",
            Action::Back => "back",
            Action::Left => "left",
            Action::Right => "right",
            Action::Jump => "jump",
            Action::Sprint => "sprint",
            Action::Crouch => "crouch",
            Action::Interact => "interact",
            Action::Inventory => "inventory",
            Action::Reload => "reload",
            Action::Drop => "drop",
            Action::Map => "map",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Forward => "Move forward",
            Action::Back => "Move back",
            Action::Left => "Strafe left",
            Action::Right => "Strafe right",
            Action::Jump => "Jump / swim up",
            Action::Sprint => "Sprint",
            Action::Crouch => "Crouch / dive",
            Action::Interact => "Interact",
            Action::Inventory => "Inventory",
            Action::Reload => "Reload",
            Action::Drop => "Drop held item",
            Action::Map => "Map",
        }
    }

    pub fn default_key(self) -> KeyCode {
        match self {
            Action::Forward => KeyCode::KeyW,
            Action::Back => KeyCode::KeyS,
            Action::Left => KeyCode::KeyA,
            Action::Right => KeyCode::KeyD,
            Action::Jump => KeyCode::Space,
            Action::Sprint => KeyCode::ShiftLeft,
            Action::Crouch => KeyCode::ControlLeft,
            Action::Interact => KeyCode::KeyE,
            Action::Inventory => KeyCode::Tab,
            Action::Reload => KeyCode::KeyR,
            Action::Drop => KeyCode::KeyG,
            Action::Map => KeyCode::KeyM,
        }
    }
}

const NAMED: &[(KeyCode, &str)] = &[
    (KeyCode::Space, "Space"),
    (KeyCode::ShiftLeft, "LShift"),
    (KeyCode::ShiftRight, "RShift"),
    (KeyCode::ControlLeft, "LCtrl"),
    (KeyCode::ControlRight, "RCtrl"),
    (KeyCode::AltLeft, "LAlt"),
    (KeyCode::AltRight, "RAlt"),
    (KeyCode::Tab, "Tab"),
    (KeyCode::Enter, "Enter"),
    (KeyCode::Backspace, "Backspace"),
    (KeyCode::CapsLock, "CapsLock"),
    (KeyCode::ArrowUp, "Up"),
    (KeyCode::ArrowDown, "Down"),
    (KeyCode::ArrowLeft, "Left"),
    (KeyCode::ArrowRight, "Right"),
    (KeyCode::KeyA, "A"),
    (KeyCode::KeyB, "B"),
    (KeyCode::KeyC, "C"),
    (KeyCode::KeyD, "D"),
    (KeyCode::KeyE, "E"),
    (KeyCode::KeyF, "F"),
    (KeyCode::KeyG, "G"),
    (KeyCode::KeyH, "H"),
    (KeyCode::KeyI, "I"),
    (KeyCode::KeyJ, "J"),
    (KeyCode::KeyK, "K"),
    (KeyCode::KeyL, "L"),
    (KeyCode::KeyM, "M"),
    (KeyCode::KeyN, "N"),
    (KeyCode::KeyO, "O"),
    (KeyCode::KeyP, "P"),
    (KeyCode::KeyQ, "Q"),
    (KeyCode::KeyR, "R"),
    (KeyCode::KeyS, "S"),
    (KeyCode::KeyT, "T"),
    (KeyCode::KeyU, "U"),
    (KeyCode::KeyV, "V"),
    (KeyCode::KeyW, "W"),
    (KeyCode::KeyX, "X"),
    (KeyCode::KeyY, "Y"),
    (KeyCode::KeyZ, "Z"),
    (KeyCode::Digit7, "7"),
    (KeyCode::Digit8, "8"),
    (KeyCode::Digit9, "9"),
    (KeyCode::Digit0, "0"),
    (KeyCode::F1, "F1"),
    (KeyCode::F2, "F2"),
    (KeyCode::F4, "F4"),
    (KeyCode::F5, "F5"),
    (KeyCode::F6, "F6"),
    (KeyCode::F7, "F7"),
    (KeyCode::F8, "F8"),
    (KeyCode::Backquote, "`"),
    (KeyCode::Minus, "-"),
    (KeyCode::Equal, "="),
    (KeyCode::BracketLeft, "["),
    (KeyCode::BracketRight, "]"),
    (KeyCode::Semicolon, ";"),
    (KeyCode::Quote, "'"),
    (KeyCode::Comma, ","),
    (KeyCode::Period, "."),
    (KeyCode::Slash, "/"),
];

/// Display / config name of a key.
pub fn key_name(k: KeyCode) -> &'static str {
    NAMED.iter().find(|(c, _)| *c == k).map_or("?", |(_, n)| *n)
}

pub fn parse_key(name: &str) -> Option<KeyCode> {
    NAMED.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(c, _)| *c)
}

/// True if a key can be bound (it is in the named table and not reserved).
pub fn bindable(k: KeyCode) -> bool {
    NAMED.iter().any(|(c, _)| *c == k)
}

/// Resolved key bindings.
#[derive(Resource, Clone, Debug)]
pub struct Keybinds {
    map: std::collections::HashMap<Action, KeyCode>,
}

impl Keybinds {
    pub fn from_settings(s: &ClientSettings) -> Self {
        let map = Action::ALL
            .iter()
            .map(|a| (*a, s.controls.keys.get(a.id()).and_then(|n| parse_key(n)).unwrap_or(a.default_key())))
            .collect();
        Self { map }
    }

    pub fn key(&self, a: Action) -> KeyCode {
        self.map.get(&a).copied().unwrap_or(a.default_key())
    }

    pub fn pressed(&self, a: Action, keys: &ButtonInput<KeyCode>) -> bool {
        keys.pressed(self.key(a))
    }

    pub fn just_pressed(&self, a: Action, keys: &ButtonInput<KeyCode>) -> bool {
        keys.just_pressed(self.key(a))
    }
}

pub struct KeysPlugin;

impl Plugin for KeysPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, init).add_systems(PreUpdate, refresh.run_if(resource_changed::<ClientSettings>));
    }
}

fn init(mut commands: Commands, settings: Res<ClientSettings>) {
    commands.insert_resource(Keybinds::from_settings(&settings));
}

fn refresh(mut binds: ResMut<Keybinds>, settings: Res<ClientSettings>) {
    *binds = Keybinds::from_settings(&settings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_key_has_a_name_and_parses_back() {
        for a in Action::ALL {
            let k = a.default_key();
            assert_ne!(key_name(k), "?", "{a:?}");
            assert_eq!(parse_key(key_name(k)), Some(k));
        }
    }

    #[test]
    fn bindings_come_from_settings() {
        let mut s = ClientSettings::default();
        s.controls.keys.insert("jump".into(), "F".into());
        let b = Keybinds::from_settings(&s);
        assert_eq!(b.key(Action::Jump), KeyCode::KeyF);
        assert_eq!(b.key(Action::Forward), KeyCode::KeyW);
    }
}
