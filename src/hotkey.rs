use std::collections::HashSet;

use rdev::Key;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Shortcuts {
    pub clipboard_window: Hotkey,
    pub child_mode: Hotkey,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            clipboard_window: Hotkey::new(ModifierKey::Ctrl, ModifierKey::Alt, TriggerKey::C),
            child_mode: Hotkey::new(ModifierKey::Ctrl, ModifierKey::Alt, TriggerKey::K),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub first_modifier: ModifierKey,
    pub second_modifier: ModifierKey,
    pub trigger: TriggerKey,
}

impl Hotkey {
    pub const fn new(
        first_modifier: ModifierKey,
        second_modifier: ModifierKey,
        trigger: TriggerKey,
    ) -> Self {
        Self {
            first_modifier,
            second_modifier,
            trigger,
        }
    }

    pub fn is_pressed_by(&self, trigger_key: Key, pressed_keys: &HashSet<Key>) -> bool {
        self.trigger.matches(trigger_key)
            && self.first_modifier.is_pressed(pressed_keys)
            && self.second_modifier.is_pressed(pressed_keys)
    }

    pub fn is_down(&self, pressed_keys: &HashSet<Key>) -> bool {
        self.trigger.is_pressed(pressed_keys)
            && self.first_modifier.is_pressed(pressed_keys)
            && self.second_modifier.is_pressed(pressed_keys)
    }

    pub fn label(&self) -> String {
        format!(
            "{}+{}+{}",
            self.first_modifier.label(),
            self.second_modifier.label(),
            self.trigger.label()
        )
    }

    pub fn normalize(&mut self) {
        if self.first_modifier == self.second_modifier {
            self.second_modifier = self.first_modifier.fallback_pair();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModifierKey {
    Ctrl,
    Alt,
    Shift,
    Meta,
}

impl ModifierKey {
    pub const ALL: [Self; 4] = [Self::Ctrl, Self::Alt, Self::Shift, Self::Meta];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
            Self::Meta => "Meta",
        }
    }

    fn is_pressed(self, pressed_keys: &HashSet<Key>) -> bool {
        match self {
            Self::Ctrl => {
                pressed_keys.contains(&Key::ControlLeft)
                    || pressed_keys.contains(&Key::ControlRight)
            }
            Self::Alt => pressed_keys.contains(&Key::Alt) || pressed_keys.contains(&Key::AltGr),
            Self::Shift => {
                pressed_keys.contains(&Key::ShiftLeft) || pressed_keys.contains(&Key::ShiftRight)
            }
            Self::Meta => {
                pressed_keys.contains(&Key::MetaLeft) || pressed_keys.contains(&Key::MetaRight)
            }
        }
    }

    fn fallback_pair(self) -> Self {
        match self {
            Self::Ctrl => Self::Alt,
            Self::Alt => Self::Ctrl,
            Self::Shift => Self::Ctrl,
            Self::Meta => Self::Ctrl,
        }
    }

    #[cfg(target_os = "windows")]
    pub fn windows_vks(self) -> &'static [u16] {
        match self {
            // Generic + left/right variants. Some keyboards report only one family,
            // so the watchdog treats any of them as a valid physical press.
            Self::Ctrl => &[0x11, 0xA2, 0xA3],
            Self::Alt => &[0x12, 0xA4, 0xA5],
            Self::Shift => &[0x10, 0xA0, 0xA1],
            Self::Meta => &[0x5B, 0x5C],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerKey {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

impl TriggerKey {
    pub const ALL: [Self; 38] = [
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::H,
        Self::I,
        Self::J,
        Self::K,
        Self::L,
        Self::M,
        Self::N,
        Self::O,
        Self::P,
        Self::Q,
        Self::R,
        Self::S,
        Self::T,
        Self::U,
        Self::V,
        Self::W,
        Self::X,
        Self::Y,
        Self::Z,
        Self::F1,
        Self::F2,
        Self::F3,
        Self::F4,
        Self::F5,
        Self::F6,
        Self::F7,
        Self::F8,
        Self::F9,
        Self::F10,
        Self::F11,
        Self::F12,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::H => "H",
            Self::I => "I",
            Self::J => "J",
            Self::K => "K",
            Self::L => "L",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::P => "P",
            Self::Q => "Q",
            Self::R => "R",
            Self::S => "S",
            Self::T => "T",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
        }
    }

    fn matches(self, key: Key) -> bool {
        matches!(
            (self, key),
            (Self::A, Key::KeyA)
                | (Self::B, Key::KeyB)
                | (Self::C, Key::KeyC)
                | (Self::D, Key::KeyD)
                | (Self::E, Key::KeyE)
                | (Self::F, Key::KeyF)
                | (Self::G, Key::KeyG)
                | (Self::H, Key::KeyH)
                | (Self::I, Key::KeyI)
                | (Self::J, Key::KeyJ)
                | (Self::K, Key::KeyK)
                | (Self::L, Key::KeyL)
                | (Self::M, Key::KeyM)
                | (Self::N, Key::KeyN)
                | (Self::O, Key::KeyO)
                | (Self::P, Key::KeyP)
                | (Self::Q, Key::KeyQ)
                | (Self::R, Key::KeyR)
                | (Self::S, Key::KeyS)
                | (Self::T, Key::KeyT)
                | (Self::U, Key::KeyU)
                | (Self::V, Key::KeyV)
                | (Self::W, Key::KeyW)
                | (Self::X, Key::KeyX)
                | (Self::Y, Key::KeyY)
                | (Self::Z, Key::KeyZ)
                | (Self::F1, Key::F1)
                | (Self::F2, Key::F2)
                | (Self::F3, Key::F3)
                | (Self::F4, Key::F4)
                | (Self::F5, Key::F5)
                | (Self::F6, Key::F6)
                | (Self::F7, Key::F7)
                | (Self::F8, Key::F8)
                | (Self::F9, Key::F9)
                | (Self::F10, Key::F10)
                | (Self::F11, Key::F11)
                | (Self::F12, Key::F12)
        )
    }

    fn is_pressed(self, pressed_keys: &HashSet<Key>) -> bool {
        pressed_keys.iter().copied().any(|key| self.matches(key))
    }

    #[cfg(target_os = "windows")]
    pub fn windows_vk(self) -> u16 {
        match self {
            Self::A => 0x41,
            Self::B => 0x42,
            Self::C => 0x43,
            Self::D => 0x44,
            Self::E => 0x45,
            Self::F => 0x46,
            Self::G => 0x47,
            Self::H => 0x48,
            Self::I => 0x49,
            Self::J => 0x4A,
            Self::K => 0x4B,
            Self::L => 0x4C,
            Self::M => 0x4D,
            Self::N => 0x4E,
            Self::O => 0x4F,
            Self::P => 0x50,
            Self::Q => 0x51,
            Self::R => 0x52,
            Self::S => 0x53,
            Self::T => 0x54,
            Self::U => 0x55,
            Self::V => 0x56,
            Self::W => 0x57,
            Self::X => 0x58,
            Self::Y => 0x59,
            Self::Z => 0x5A,
            Self::F1 => 0x70,
            Self::F2 => 0x71,
            Self::F3 => 0x72,
            Self::F4 => 0x73,
            Self::F5 => 0x74,
            Self::F6 => 0x75,
            Self::F7 => 0x76,
            Self::F8 => 0x77,
            Self::F9 => 0x78,
            Self::F10 => 0x79,
            Self::F11 => 0x7A,
            Self::F12 => 0x7B,
        }
    }
}
