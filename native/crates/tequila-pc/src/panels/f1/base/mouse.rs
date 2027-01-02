//! What the menu asks of the keyboard and the mouse, answered by [`tequila_input::mnk`] and its `bindings.ini`.
//!
//! Darner has a row for each thing a player does, the engine's side a line for each button of a pad: Darner's `sprint` and `confirm` are both on
//! the line `A`. [`LINES`] says which rows a line is made of. A row with no line has nothing in this program that would do it
//! ([`super::ready`] says so).
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering::*};
use std::sync::{Mutex, PoisonError};

use tequila_input::layouts::{self, Layout};
use tequila_input::{mnk, pads, strength, vibration};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}
/// The input sent by left click on foot when the player is unarmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum LmbMelee {
    #[default]
    Off,
    B,
    X,
    XAndTrigger,
}
impl LmbMelee {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "0" | "false" | "off" => Some(Self::Off),
            "b" => Some(Self::B),
            "x" => Some(Self::X),
            "1" | "true" | "on" => Some(Self::XAndTrigger),
            _ => None,
        }
    }

    pub(crate) fn ini_value(self) -> &'static str {
        match self {
            Self::Off => "0",
            Self::B => "b",
            Self::X => "x",
            Self::XAndTrigger => "1",
        }
    }
}
pub use tequila_input::AutoCenterMode;

/// A row of the key list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ControlMeta {
    pub(crate) key: &'static str,
    pub(crate) aliases: &'static [&'static str],
    pub(crate) label: &'static str,
    pub(crate) about: &'static str,
    pub(crate) default_text: &'static str,
}

/// Ordered list of the keys on the Controls page.
pub(crate) const CONTROLS: &[ControlMeta] = &[
    ControlMeta {
        key: "move_up",
        aliases: &["moveup"],
        label: "Move forward / Gas",
        about: "Move forward on foot. Gas in a vehicle only with Keyboard driving on (Vehicle section; applies after a restart); otherwise LMB.",
        default_text: "W",
    },
    ControlMeta {
        key: "move_down",
        aliases: &["movedown"],
        label: "Move backward / Brake",
        about: "Move backward on foot. Brake/reverse in a vehicle only with Keyboard driving on (Vehicle section; applies after a restart); otherwise RMB.",
        default_text: "S",
    },
    ControlMeta {
        key: "move_left",
        aliases: &["moveleft"],
        label: "Move left / Steer left",
        about: "Strafe left on foot, or steer left in a vehicle.",
        default_text: "A",
    },
    ControlMeta {
        key: "move_right",
        aliases: &["moveright"],
        label: "Move right / Steer right",
        about: "Strafe right on foot, or steer right in a vehicle.",
        default_text: "D",
    },
    ControlMeta {
        key: "look_up",
        aliases: &["lookup"],
        label: "Look up",
        about: "Push the right stick up from a key or mouse button.",
        default_text: "I",
    },
    ControlMeta {
        key: "look_down",
        aliases: &["lookdown"],
        label: "Look down",
        about: "Push the right stick down from a key or mouse button.",
        default_text: "K",
    },
    ControlMeta {
        key: "look_left",
        aliases: &["lookleft"],
        label: "Look left",
        about: "Push the right stick left from a key or mouse button.",
        default_text: "J",
    },
    ControlMeta {
        key: "look_right",
        aliases: &["lookright"],
        label: "Look right",
        about: "Push the right stick right from a key or mouse button.",
        default_text: "L",
    },
    ControlMeta {
        key: "sprint",
        aliases: &["a"],
        label: "Jump / Confirm (A)",
        about: "Default game layout: jump on foot, confirm in menus, handbrake in vehicles.",
        default_text: "Shift",
    },
    ControlMeta {
        key: "jump",
        aliases: &["x"],
        label: "Melee (X)",
        about: "Default game layout: melee on foot and contextual actions.",
        default_text: "Space",
    },
    ControlMeta {
        key: "reload",
        aliases: &["b"],
        label: "Crouch / Back (B)",
        about: "Default game layout: crouch on foot and go back in menus.",
        default_text: "R",
    },
    ControlMeta {
        key: "enter_vehicle",
        aliases: &["y"],
        label: "Enter / Hijack (Y)",
        about: "Xbox Y: enter, hijack, or exit vehicles.",
        default_text: "F",
    },
    ControlMeta {
        key: "interact",
        aliases: &[],
        label: "Interact (D-pad Right)",
        about: "Context interact action (also drives D-pad Right).",
        default_text: "E",
    },
    ControlMeta {
        key: "confirm",
        aliases: &[],
        label: "Confirm (menus)",
        about: "Accepts in menus, prompts and on the phone (A there); never jumps.",
        default_text: "Enter",
    },
    ControlMeta {
        key: "cancel",
        aliases: &[],
        label: "Back (menus)",
        about: "Goes back in menus, prompts and on the phone (B there); never crouches.",
        default_text: "Backspace",
    },
    ControlMeta {
        key: "weapon_wheel",
        aliases: &["lb"],
        label: "Weapon wheel (LB)",
        about: "Left bumper: hold to open the weapon/item wheel.",
        default_text: "Tab",
    },
    ControlMeta {
        key: "cover",
        aliases: &["rb"],
        label: "Cover / Next inventory (RB)",
        about: "Take cover on foot, switch inventory panels while holding the wheel key, fire from vehicles.",
        default_text: "Q",
    },
    ControlMeta {
        key: "crouch",
        aliases: &["ls"],
        label: "Sprint / Horn (LS)",
        about: "Default game layout: sprint on foot, horn in vehicles.",
        default_text: "Ctrl",
    },
    ControlMeta {
        key: "look_behind",
        aliases: &["rs"],
        label: "Look behind (RS)",
        about: "Right stick click: look behind you. An unassigned middle click also sends this input.",
        default_text: "C",
    },
    ControlMeta {
        key: "focus",
        aliases: &[],
        label: "Focus / Special (LS+RS)",
        about: "Presses LS + RS together in one button (CapsLock, Mouse4, Mouse5, or any key).",
        default_text: "CapsLock",
    },
    ControlMeta {
        key: "menu",
        aliases: &["start"],
        label: "Pause / Menu (Start)",
        about: "Open the pause menu.",
        default_text: "Esc",
    },
    ControlMeta {
        key: "view",
        aliases: &["back", "select"],
        label: "Map / View (Back)",
        about: "Tap: open the map. Hold: the prompts that ask to hold it, such as showing a new marker on the map.",
        default_text: "V",
    },
    ControlMeta {
        key: "dpad_up",
        aliases: &["dpadup"],
        label: "D-pad Up (Phone)",
        about: "D-pad Up: phone / menu up.",
        default_text: "Up",
    },
    ControlMeta {
        key: "dpad_down",
        aliases: &["dpaddown"],
        label: "D-pad Down",
        about: "D-pad Down: character switch / menu down.",
        default_text: "Down",
    },
    ControlMeta {
        key: "dpad_left",
        aliases: &["dpadleft"],
        label: "D-pad Left",
        about: "D-pad Left: context action / menu left.",
        default_text: "Left",
    },
    ControlMeta {
        key: "dpad_right",
        aliases: &["dpadright"],
        label: "D-pad Right",
        about: "D-pad Right: interact / menu right.",
        default_text: "Right",
    },
    ControlMeta {
        key: "shoot_key",
        aliases: &["rt"],
        label: "Shoot fallback (RT)",
        about: "Keyboard fallback for Right Trigger (LMB always fires/accelerates).",
        default_text: "Mouse1",
    },
    ControlMeta {
        key: "aim_key",
        aliases: &["lt"],
        label: "Aim fallback (LT)",
        about: "Keyboard fallback for Left Trigger (RMB always aims/brakes).",
        default_text: "Mouse2",
    },
    ControlMeta {
        key: "handbrake",
        aliases: &["driverhandbrake"],
        label: "Driving handbrake (A)",
        about: "Vehicle handbrake when keyboard_driving=1 (yields to X in Cinematic Camera for Auto Drive).",
        default_text: "Space",
    },
    ControlMeta {
        key: "right_stick_mouse",
        aliases: &["rightstickmouse"],
        label: "Mouse -> Right stick",
        about: "Hold under LARP_MOUSE_CAMERA=direct to steer the 360-degree Right Stick with mouse (minigames).",
        default_text: "Alt",
    },
    ControlMeta {
        key: "walk",
        aliases: &[],
        label: "Walk (hold)",
        about: "Hold to walk slowly: the left stick is shortened to walk_scale (LARP_WALK_SCALE, 0.4). Unbound unless set here or by LARP_WALK_KEY.",
        default_text: "none",
    },
    ControlMeta {
        key: "horn",
        aliases: &[],
        label: "Horn (in vehicle)",
        about: "Hold to sound the horn in a vehicle: works the game's own horn action (VEH_HORN) through the script hook (build 1.0.2.1), so it never boosts, whatever the throttle does. Without the hook it presses LS at the wheel (keyboard_driving) and lets the throttle go. Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "N",
    },
    ControlMeta {
        key: "nitrous",
        aliases: &["n2o", "nitro"],
        label: "Nitrous (in vehicle)",
        about: "Hold with the gas to fire nitrous in a vehicle: works the game's own boost action (VEH_CAR_BOOST) through the script hook (build 1.0.2.1) and presses LS a moment after the gas, as the pad boosts (it gives no throttle of its own). Without the hook it presses LS with full throttle at the wheel (keyboard_driving). Replaces that key's on-foot action, and Shift / Ctrl lean, in a vehicle. Unbound by default; Shift leans in Classic PC, so pick a free key.",
        default_text: "none",
    },
    ControlMeta {
        key: "radio_wheel",
        aliases: &[],
        label: "Radio / vehicle menu (in vehicle)",
        about: "While driving (keyboard_driving): D-pad Left, the indicator / vehicle menu at the wheel. A shared Cover / Next inventory key resumes its RB binding while the wheel is open.",
        default_text: "none",
    },
    ControlMeta {
        key: "screenshot",
        aliases: &["screen_shot"],
        label: "Screenshot",
        about: "Saves a screenshot as a PNG in the screenshots folder inside the Tequila folder (HDR is turned into SDR). Works with mouse and keyboard on or off. F12 by default.",
        default_text: "F12",
    },
    ControlMeta {
        key: "headlights",
        aliases: &[],
        label: "Headlights (in vehicle)",
        about: "In a vehicle: switches the headlights with the game's own headlight action (VEH_HEADLIGHT) through the script hook (build 1.0.2.1), so holding it never ducks (Duck has its own key). Without the hook it presses X at the wheel (keyboard_driving), which ducks when held. Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "H",
    },
    // Keys that work one game action each (`actions::GAME_ACTIONS`), through
    // the script hook: their pad button does several things.
    ControlMeta {
        key: "headlight_mode",
        aliases: &[],
        label: "Headlights: next mode (in vehicle)",
        about: "In a vehicle: the game's next-headlight-mode action (VEH_HEADLIGHT_NEXT), for example full beam. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "vehicle_duck",
        aliases: &[],
        label: "Duck (in vehicle)",
        about: "Hold in a vehicle to duck (VEH_DUCK); on the pad this is X held, which also switches the headlights. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "auto_drive",
        aliases: &[],
        label: "Auto drive on / off (in vehicle)",
        about: "In a vehicle: turns auto drive on or off (VEH_AUTODRIVE_TOGGLE); on the pad it shares X with the headlights and needs the cinematic camera. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "cinematic_camera",
        aliases: &[],
        label: "Cinematic camera (in vehicle)",
        about: "In a vehicle: the game's cinematic camera action (CINEMATIC_CAM). Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "indicator_left",
        aliases: &[],
        label: "Indicator left (in vehicle)",
        about: "In a vehicle: the left indicator (VEH_INDICATOR_LEFT), which the pad reaches through the D-pad Left vehicle menu. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "indicator_right",
        aliases: &[],
        label: "Indicator right (in vehicle)",
        about: "In a vehicle: the right indicator (VEH_INDICATOR_RIGHT), which the pad reaches through the D-pad Left vehicle menu. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "radio_next",
        aliases: &[],
        label: "Next radio station (in vehicle)",
        about: "In a vehicle: the next radio station (VEH_NEXT_RADIO), without the D-pad Left wheel. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "radio_previous",
        aliases: &[],
        label: "Previous radio station (in vehicle)",
        about: "In a vehicle: the previous radio station (VEH_PREV_RADIO), without the D-pad Left wheel. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "radio_off",
        aliases: &[],
        label: "Radio on / off (in vehicle)",
        about: "In a vehicle: turns the radio on or off (VEH_RADIO_ON_OFF). Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "exit_vehicle",
        aliases: &[],
        label: "Exit vehicle",
        about: "In a vehicle: get out (VEH_EXIT); on the pad Y also enters and hijacks on foot. Needs build 1.0.2.1 (script hook). Replaces that key's on-foot action in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "holster",
        aliases: &[],
        label: "Holster / draw weapon",
        about: "On foot or in a vehicle: puts the weapon away or draws it (TOGGLE_HOLSTER / VEH_TOGGLE_HOLSTER), without the weapon wheel that LB opens when held. Needs build 1.0.2.1 (script hook). The key does nothing else on foot or in a vehicle. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "sprint_on_foot",
        aliases: &[],
        label: "Sprint (on foot)",
        about: "On foot: sprint (SPRINT); on the pad LS, which is the horn and nitrous in a vehicle. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "jump_on_foot",
        aliases: &[],
        label: "Jump (on foot)",
        about: "On foot: jump (JUMP); on the pad A, which is also the handbrake and confirm. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "crouch_on_foot",
        aliases: &[],
        label: "Crouch (on foot)",
        about: "On foot: crouch (DUCK); on the pad B, which is also back in menus. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "take_cover",
        aliases: &[],
        label: "Take cover (on foot)",
        about: "On foot: take cover (COVER); on the pad RB, which also switches wheel panels and fires from vehicles. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "phone",
        aliases: &[],
        label: "Phone (on foot)",
        about: "On foot: takes out the phone (PHONE); on the pad D-pad Up, which also moves up in menus. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "switch_character",
        aliases: &[],
        label: "Switch character (on foot)",
        about: "On foot: switches to the other character at once (SWITCH_CHARACTER); on the pad D-pad Down, whose hold opens the character wheel. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "character_wheel",
        aliases: &[],
        label: "Character wheel (on foot)",
        about: "On foot: hold for the character wheel (CHARACTER_WHEEL); on the pad D-pad Down held. Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "special_ability",
        aliases: &[],
        label: "Special ability (on foot)",
        about: "On foot: the special ability (SPECIAL_ABILITY); on the pad LS and RS together (Focus / Special). Needs build 1.0.2.1 (script hook). In a vehicle the key keeps its other bindings. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "map_key",
        aliases: &[],
        label: "Map",
        about: "Opens the map (MAP) anywhere, without the pause menu. Needs build 1.0.2.1 (script hook). The key does nothing else. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "skip_cutscene",
        aliases: &[],
        label: "Skip cutscene",
        about: "Hold to skip a cutscene (SKIP_CUTSCENE), which the pad shares with A. Needs build 1.0.2.1 (script hook). The key does nothing else. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "left_stick_drag",
        aliases: &[],
        label: "Puzzle drag: left stick (hold)",
        about: "For left-stick puzzles, hold the binding and move the mouse. Releasing it centers the stick. Classic PC uses Mouse4.",
        default_text: "none",
    },
    ControlMeta {
        key: "right_stick_drag",
        aliases: &[],
        label: "Puzzle drag: right stick (R icon)",
        about: "When a puzzle shows the R stick icon, hold R or Mouse5 and move the mouse. Releasing it centers the stick. The binding can be changed here.",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_throttle_up",
        aliases: &["flightthrottleup"],
        label: "Aircraft: throttle up / climb",
        about: "Pilot seat only: plane throttle, helicopter climb (Right Trigger). Replaces the key's normal action while flying. Unbound by default (Classic PC profile: W, Num+).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_throttle_down",
        aliases: &["flightthrottledown"],
        label: "Aircraft: throttle down / descend",
        about: "Pilot seat only: plane brake / reverse, helicopter descend (Left Trigger). Unbound by default (Classic PC profile: S, Num-).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_yaw_left",
        aliases: &["flightyawleft"],
        label: "Aircraft: yaw left (X)",
        about: "Pilot seat only: yaw / rudder left (sends X, the game's aircraft scheme). Unbound by default (Classic PC profile: A, Num7).",
        default_text: "Q",
    },
    ControlMeta {
        key: "flight_yaw_right",
        aliases: &["flightyawright"],
        label: "Aircraft: yaw right (B)",
        about: "Pilot seat only: yaw / rudder right (sends B, the game's aircraft scheme). Unbound by default (Classic PC profile: D, Num9).",
        default_text: "E",
    },
    ControlMeta {
        key: "flight_pitch_down",
        aliases: &["flightpitchdown"],
        label: "Aircraft: pitch forward (nose down)",
        about: "Pilot seat only: left stick forward. Unbound by default (Classic PC profile: Num8, I).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_pitch_up",
        aliases: &["flightpitchup"],
        label: "Aircraft: pitch back (nose up)",
        about: "Pilot seat only: left stick back (lift off / climb). Unbound by default (Classic PC profile: Num5, K).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_roll_left",
        aliases: &["flightrollleft"],
        label: "Aircraft: roll left",
        about: "Pilot seat only: left stick left. Unbound by default (Classic PC profile: Num4, J).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_roll_right",
        aliases: &["flightrollright"],
        label: "Aircraft: roll right",
        about: "Pilot seat only: left stick right. Unbound by default (Classic PC profile: Num6, L).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_fire",
        aliases: &["flightfire"],
        label: "Aircraft: fire (RB)",
        about: "Pilot seat only: fire the aircraft's weapons (sends RB, the game's aircraft scheme). Unbound by default (Classic PC profile: Space, Num0).",
        default_text: "none",
    },
    ControlMeta {
        key: "flight_gear",
        aliases: &["flightgear"],
        label: "Aircraft: landing gear (L3)",
        about: "Pilot seat only: landing gear (sends Left Stick click). Unbound by default (Classic PC profile: G).",
        default_text: "G",
    },
    ControlMeta {
        key: "trigger_strength_up",
        aliases: &[],
        label: "Trigger strength up",
        about: "Raises how hard keys and mouse buttons press the triggers (LT and RT) by the step, while playing. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "trigger_strength_down",
        aliases: &[],
        label: "Trigger strength down",
        about: "Lowers how hard keys and mouse buttons press the triggers (LT and RT) by the step, while playing. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "lt_strength_up",
        aliases: &[],
        label: "LT strength up",
        about: "Raises how hard keys and mouse buttons press the left trigger (LT) alone by the step, while playing. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "lt_strength_down",
        aliases: &[],
        label: "LT strength down",
        about: "Lowers how hard keys and mouse buttons press the left trigger (LT) alone by the step, while playing. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "rt_strength_up",
        aliases: &[],
        label: "RT strength up",
        about: "Raises how hard keys and mouse buttons press the right trigger (RT) alone by the step, while playing. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "rt_strength_down",
        aliases: &[],
        label: "RT strength down",
        about: "Lowers how hard keys and mouse buttons press the right trigger (RT) alone by the step, while playing. Unbound by default.",
        default_text: "none",
    },
    ControlMeta {
        key: "quick_throw",
        aliases: &[],
        label: "Quick throw",
        about: "Throw what is in the hand for throwing, on foot.",
        default_text: "G",
    },
    ControlMeta {
        key: "switch_shoulder",
        aliases: &[],
        label: "Switch shoulder",
        about: "While aiming on foot: look over the other shoulder.",
        default_text: "X",
    },
    ControlMeta {
        key: "dive",
        aliases: &[],
        label: "Dive",
        about: "While moving on foot: dive.",
        default_text: "Ctrl",
    },
    ControlMeta {
        key: "vehicle_aim",
        aliases: &[],
        label: "Aim from a vehicle",
        about: "Hold to aim a weapon out of a vehicle.",
        default_text: "Mouse2",
    },
];
pub(crate) fn parse_vk(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_uppercase();
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(b);
        }
    }
    if let Some(hex) = s.strip_prefix("0X") {
        if let Ok(v) = u8::from_str_radix(hex, 16) {
            return Some(v);
        }
    }
    match s.as_str() {
        "WHEELUP" => Some(WHEEL_UP),
        "WHEELDOWN" => Some(WHEEL_DOWN),
        "MOUSE1" | "LMB" | "LEFTMOUSE" => Some(0x01),
        "MOUSE2" | "RMB" | "RIGHTMOUSE" => Some(0x02),
        "MOUSE3" | "MMB" => Some(0x04),
        "MOUSE4" | "XBUTTON1" => Some(0x05),
        "MOUSE5" | "XBUTTON2" => Some(0x06),
        "SPACE" | "SPACEBAR" => Some(0x20),
        "SHIFT" => Some(0x10),
        "LSHIFT" | "LEFT_SHIFT" | "LEFTSHIFT" => Some(0xA0),
        "RSHIFT" | "RIGHT_SHIFT" | "RIGHTSHIFT" => Some(0xA1),
        "CTRL" | "CONTROL" => Some(0x11),
        "LCTRL" | "LCONTROL" | "LEFT_CTRL" | "LEFTCTRL" => Some(0xA2),
        "RCTRL" | "RCONTROL" | "RIGHT_CTRL" | "RIGHTCTRL" => Some(0xA3),
        "ALT" | "MENU" => Some(0x12),
        "LALT" | "LMENU" | "LEFT_ALT" | "LEFTALT" => Some(0xA4),
        "RALT" | "RMENU" | "RIGHT_ALT" | "RIGHTALT" => Some(0xA5),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "ESC" | "ESCAPE" => Some(0x1B),
        "BACKSPACE" | "BACK" => Some(0x08),
        "UP" | "ARROW_UP" => Some(0x26),
        "DOWN" | "ARROW_DOWN" => Some(0x28),
        "LEFT" | "ARROW_LEFT" => Some(0x25),
        "RIGHT" | "ARROW_RIGHT" => Some(0x27),
        "CAPSLOCK" | "CAPS" => Some(0x14),
        "INSERT" | "INS" => Some(0x2D),
        "DELETE" | "DEL" => Some(0x2E),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PAGEUP" | "PGUP" => Some(0x21),
        "PAGEDOWN" | "PGDN" => Some(0x22),
        "F1" => Some(0x70),
        "F2" => Some(0x71),
        "F3" => Some(0x72),
        "F4" => Some(0x73),
        "F5" => Some(0x74),
        "F6" => Some(0x75),
        "F7" => Some(0x76),
        "F8" => Some(0x77),
        "F9" => Some(0x78),
        "F10" => Some(0x79),
        "F11" => Some(0x7A),
        "F12" => Some(0x7B),
        "NUM0" | "NUMPAD0" => Some(0x60),
        "NUM1" | "NUMPAD1" => Some(0x61),
        "NUM2" | "NUMPAD2" => Some(0x62),
        "NUM3" | "NUMPAD3" => Some(0x63),
        "NUM4" | "NUMPAD4" => Some(0x64),
        "NUM5" | "NUMPAD5" => Some(0x65),
        "NUM6" | "NUMPAD6" => Some(0x66),
        "NUM7" | "NUMPAD7" => Some(0x67),
        "NUM8" | "NUMPAD8" => Some(0x68),
        "NUM9" | "NUMPAD9" => Some(0x69),
        "NUMMULTIPLY" | "NUMPADMULTIPLY" | "NUM*" => Some(0x6A),
        "NUMADD" | "NUMPADADD" | "NUMPLUS" | "NUM+" => Some(0x6B),
        "NUMSUBTRACT" | "NUMPADSUBTRACT" | "NUMMINUS" | "NUM-" => Some(0x6D),
        "NUMDECIMAL" | "NUMPADDECIMAL" | "NUM." => Some(0x6E),
        "NUMDIVIDE" | "NUMPADDIVIDE" | "NUM/" => Some(0x6F),
        "MINUS" | "-" => Some(0xBD),
        "EQUALS" | "PLUS" | "=" => Some(0xBB),
        "COMMA" | "," => Some(0xBC),
        "PERIOD" | "DOT" | "." => Some(0xBE),
        "SLASH" | "/" => Some(0xBF),
        "SEMICOLON" | ";" => Some(0xBA),
        "LBRACKET" | "[" => Some(0xDB),
        "RBRACKET" | "]" => Some(0xDD),
        "BACKSLASH" | "\\" => Some(0xDC),
        "GRAVE" | "TILDE" | "`" => Some(0xC0),
        "QUOTE" | "'" => Some(0xDE),
        _ => None,
    }
}
pub(crate) fn vk_name(vk: u8) -> String {
    if vk == WHEEL_UP { return "WheelUp".into(); }
    if vk == WHEEL_DOWN { return "WheelDown".into(); }
    if vk.is_ascii_uppercase() || vk.is_ascii_digit() {
        return (vk as char).to_string();
    }
    match vk {
        0x01 => "Mouse1".to_owned(),
        0x02 => "Mouse2".to_owned(),
        0x04 => "Mouse3".to_owned(),
        0x05 => "Mouse4".to_owned(),
        0x06 => "Mouse5".to_owned(),
        0x20 => "Space".to_owned(),
        0x10 => "Shift".to_owned(),
        0xA0 => "LShift".to_owned(),
        0xA1 => "RShift".to_owned(),
        0x11 => "Ctrl".to_owned(),
        0xA2 => "LCtrl".to_owned(),
        0xA3 => "RCtrl".to_owned(),
        0x12 => "Alt".to_owned(),
        0xA4 => "LAlt".to_owned(),
        0xA5 => "RAlt".to_owned(),
        0x09 => "Tab".to_owned(),
        0x0D => "Enter".to_owned(),
        0x1B => "Esc".to_owned(),
        0x08 => "Backspace".to_owned(),
        0x26 => "Up".to_owned(),
        0x28 => "Down".to_owned(),
        0x25 => "Left".to_owned(),
        0x27 => "Right".to_owned(),
        0x14 => "CapsLock".to_owned(),
        0x2D => "Insert".to_owned(),
        0x2E => "Delete".to_owned(),
        0x24 => "Home".to_owned(),
        0x23 => "End".to_owned(),
        0x21 => "PageUp".to_owned(),
        0x22 => "PageDown".to_owned(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x6A => "NumMultiply".to_owned(),
        0x6B => "NumAdd".to_owned(),
        0x6D => "NumSubtract".to_owned(),
        0x6E => "NumDecimal".to_owned(),
        0x6F => "NumDivide".to_owned(),
        0xBD => "Minus".to_owned(),
        0xBB => "Equals".to_owned(),
        0xBC => "Comma".to_owned(),
        0xBE => "Period".to_owned(),
        0xBF => "Slash".to_owned(),
        0xBA => "Semicolon".to_owned(),
        0xDB => "LBracket".to_owned(),
        0xDD => "RBracket".to_owned(),
        0xDC => "Backslash".to_owned(),
        0xC0 => "Grave".to_owned(),
        0xDE => "Quote".to_owned(),
        other => format!("0x{other:02X}"),
    }
}
pub(crate) fn normalize_rebind_vk(vk: u8) -> u8 {
    match vk {
        0xA0 | 0xA1 => 0x10, // LShift / RShift -> Shift
        0xA2 | 0xA3 => 0x11, // LCtrl / RCtrl -> Ctrl
        0xA4 | 0xA5 => 0x12, // LAlt / RAlt -> Alt
        other => other,
    }
}
pub(crate) fn decode_controls(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], word: fn([u8; 2]) -> u16| {
        let words = rest.chunks_exact(2).map(|c| word([c[0], c[1]]));
        char::decode_utf16(words)
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}
/// A key text from a settings file checked and written the way the file
/// keeps it: each key name known (`none` for unbound), none otherwise.
pub(crate) fn clean_binding(text: &str) -> Option<String> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("unbound") {
        return Some("none".to_owned());
    }
    let names: Option<Vec<String>> = t.split(',').map(|p| parse_vk(p.trim()).map(vk_name)).collect();
    names.filter(|n| !n.is_empty()).map(|n| n.join(", "))
}
/// What a settings import changes in `controls.ini` (the F10 Controls tab's
/// own values, each checked by the caller); every part is optional.
#[derive(Default)]
pub(crate) struct ControlsImport {
    pub(crate) profile: Option<Profile>,
    pub(crate) enabled: Option<bool>,
    pub(crate) sensitivity: Option<f32>,
    pub(crate) invert_y: Option<bool>,
    pub(crate) wheel_invert: Option<bool>,
    pub(crate) vehicle_auto_center: Option<AutoCenterMode>,
    pub(crate) keyboard_driving: Option<bool>,
    pub(crate) lmb_melee: Option<LmbMelee>,
    pub(crate) vibration: Vec<(&'static str, String)>,
    /// Control key (`CONTROLS`) and its key text (`clean_binding`'s).
    pub(crate) binds: Vec<(&'static str, String)>,
}
/// A set of key & mouse bindings the F10 Controls tab can switch between.
///
/// `Modern` is the built-in layout (a file without binding keys); `Classic` is the
/// classic PC action-game layout (`CLASSIC_PRESET`); `Custom` is whatever the file
/// says, and is what any single rebind, clear or hand-edit turns the profile into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    Darner,
    Modern,
    Classic,
    Custom,
}
impl Profile {
    pub(crate) const ALL: [Profile; 4] = [Profile::Darner, Profile::Classic, Profile::Modern, Profile::Custom];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Profile::Darner => "tequila",
            Profile::Modern => "modern",
            Profile::Classic => "classic",
            Profile::Custom => "custom",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Profile::Darner => "Tequila (default)",
            Profile::Modern => "Modern PC",
            Profile::Classic => "Classic PC",
            Profile::Custom => "Custom",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Profile> {
        match text.trim().to_ascii_lowercase().as_str() {
            "modern" | "default" => Some(Profile::Modern),
            "tequila" => Some(Profile::Darner),
            "classic" => Some(Profile::Classic),
            "custom" => Some(Profile::Custom),
            _ => None,
        }
    }
}

/// The mouse wheel's notches as keys, as `mnk` numbers them.
const WHEEL_UP: u8 = 0x0e;
const WHEEL_DOWN: u8 = 0x0f;

/// The lines of `bindings.ini` and the rows each is made of. Of two rows on one line the second has the keys it is known to have
/// ([`second_keys`]), and the first all others.
const LINES: &[(&str, &[&str])] = &[
    ("MoveUp", &["move_up"]),
    ("MoveDown", &["move_down"]),
    ("MoveLeft", &["move_left"]),
    ("MoveRight", &["move_right"]),
    ("LookUp", &["look_up"]),
    ("LookDown", &["look_down"]),
    ("LookLeft", &["look_left"]),
    ("LookRight", &["look_right"]),
    ("A", &["sprint", "confirm"]),
    ("B", &["reload", "cancel"]),
    ("X", &["jump"]),
    ("Y", &["enter_vehicle"]),
    ("LB", &["weapon_wheel"]),
    ("RB", &["cover"]),
    ("LS", &["crouch"]),
    ("RS", &["look_behind"]),
    ("RT", &["shoot_key"]),
    ("LT", &["aim_key"]),
    ("Menu", &["menu"]),
    ("View", &["view"]),
    ("DpadUp", &["dpad_up"]),
    ("DpadDown", &["dpad_down"]),
    ("DpadLeft", &["dpad_left"]),
    ("DpadRight", &["dpad_right", "interact"]),
    ("Focus", &["focus"]),
    ("Handbrake", &["handbrake"]),
    ("RightStickMouse", &["right_stick_mouse"]),
    ("Horn", &["horn"]),
    ("Headlights", &["headlights"]),
    ("Walk", &["walk"]),
    ("Sprint", &["sprint_on_foot"]),
    ("QuickThrow", &["quick_throw"]),
    ("SwitchShoulder", &["switch_shoulder"]),
    ("Dive", &["dive"]),
    ("VehicleAim", &["vehicle_aim"]),
    ("AircraftGear", &["flight_gear"]),
    ("AircraftYawLeft", &["flight_yaw_left"]),
    ("AircraftYawRight", &["flight_yaw_right"]),
    ("AircraftPitchForward", &["flight_pitch_down"]),
    ("AircraftPitchBack", &["flight_pitch_up"]),
];

/// Rows that are lines of Darner's own file here too.
const DARNERS: &[&str] =
    &["screenshot", "trigger_strength_up", "trigger_strength_down", "lt_strength_up", "lt_strength_down", "rt_strength_up", "rt_strength_down"];

/// The lines that take one key only.
const ONE_KEY: &[&str] =
    &["Horn", "Handbrake", "AircraftYawLeft", "AircraftYawRight", "AircraftGear", "Headlights", "QuickThrow", "SwitchShoulder", "Dive", "VehicleAim", "RightStickMouse"];

/// Rows that are lines of Darner's own file: those, and the keys of the game's own actions.
fn is_darners(row: &str) -> bool {
    DARNERS.contains(&row) || tequila_input::actions::is(row)
}

fn line_of(row: &str) -> Option<(&'static str, &'static [&'static str])> {
    LINES.iter().copied().find(|(_, rows)| rows.contains(&row))
}

/// Whether anything here does what row `row` says.
pub(crate) fn there_is(row: &str) -> bool {
    line_of(row).is_some() || is_darners(row)
}

/// A line of Darner's own file, from now on.
fn keep(row: &str, value: &str) -> Result<PathBuf, String> {
    let path = tequila_input::keep_in_controls_ini(&[(row, value)])?;
    if row == "screenshot" {
        tequila_input::screenshot_keys_changed();
    } else if tequila_input::actions::is(row) {
        tequila_input::actions::bind(tequila_input::kept_in_controls_ini);
    } else if DARNERS.contains(&row) {
        tequila_input::strength::bind(tequila_input::kept_in_controls_ini);
    }
    Ok(path)
}

/// The keys in a text of them, as names.
fn names(text: &str) -> Vec<String> {
    text.split(',').filter_map(|name| parse_vk(name).map(vk_name)).collect()
}

fn joined(keys: &[String]) -> String {
    if keys.is_empty() { "none".into() } else { keys.join(", ") }
}

fn keys_of_line(line: &str) -> Vec<String> {
    names(&mnk::format_binding(line))
}

/// The keys the second row of a line got here, while this program runs. (Afterwards it is known by the keys it usually has.)
static SECOND: Mutex<Vec<(&'static str, Vec<String>)>> = Mutex::new(Vec::new());

fn second_keys(row: &'static str) -> Vec<String> {
    let given = SECOND.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(of, _)| *of == row).map(|(_, keys)| keys.clone());
    given.unwrap_or_else(|| names(usual(row)))
}

fn usual(row: &str) -> &'static str {
    CONTROLS.iter().find(|m| m.key == row).map_or("none", |m| m.default_text)
}

/// The keys of a row: its part of its line.
fn keys_of(row: &str) -> Vec<String> {
    if is_darners(row) {
        return tequila_input::kept_in_controls_ini(row).map_or_else(|| names(usual(row)), |said| names(&said));
    }
    let Some((line, rows)) = line_of(row) else { return Vec::new() };
    let all = keys_of_line(line);
    let &[first, second] = rows else { return all };
    let of_second = second_keys(second);
    all.into_iter().filter(|key| of_second.contains(key) == (row != first)).collect()
}

/// Writes the keys of a row into its line; the other row on that line keeps its own.
fn write(row: &str, keys: &[String]) -> Result<PathBuf, String> {
    if is_darners(row) {
        return keep(row, &joined(keys));
    }
    let (line, rows) = line_of(row).ok_or_else(|| format!("nothing here does `{row}` yet"))?;
    let mut all = keys.to_vec();
    if ONE_KEY.contains(&line) {
        all.truncate(1);
    }
    if let &[first, second] = rows {
        let others = keys_of(if row == first { second } else { first });
        all = if row == first { all } else { others.clone() };
        for key in if row == first { &others[..] } else { keys } {
            if !all.contains(key) {
                all.push(key.clone());
            }
        }
        let seconds = if row == second { keys.to_vec() } else { others };
        let mut known = SECOND.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|(of, _)| *of != second);
        known.push((second, seconds));
    }
    mnk::set_binding_text(line, &joined(&all))
}

pub(crate) fn format_binding(row: &str) -> String {
    let keys = keys_of(row);
    if keys.is_empty() { "(unbound)".into() } else { keys.join(", ") }
}

/// The keys of a row as a file has them: `none` without one, nothing for a row nobody knows.
pub(crate) fn binding_text(row: &str) -> Option<String> {
    CONTROLS.iter().any(|m| m.key == row).then(|| joined(&keys_of(row)))
}

/// `vk` in the place of the row's first key.
pub(crate) fn rebind_control(row: &str, vk: u8) -> Result<(String, PathBuf), String> {
    let (new, mut keys) = (vk_name(normalize_rebind_vk(vk)), keys_of(row));
    if !keys.contains(&new) {
        if keys.is_empty() { keys.push(new) } else { keys[0] = new }
    }
    let path = write(row, &keys)?;
    Ok((joined(&keys), path))
}

/// `vk` besides the keys the row has.
pub(crate) fn add_control_key(row: &str, vk: u8) -> Result<(String, PathBuf), String> {
    let (new, mut keys) = (vk_name(normalize_rebind_vk(vk)), keys_of(row));
    if line_of(row).is_some_and(|(line, _)| ONE_KEY.contains(&line)) {
        keys.clear();
    }
    if !keys.contains(&new) {
        keys.push(new);
    }
    let path = write(row, &keys)?;
    Ok((joined(&keys), path))
}

pub(crate) fn clear_control(row: &str) -> Result<PathBuf, String> {
    write(row, &[])
}

/// The labels of the other rows with that key.
pub(crate) fn rows_sharing_key(row: &str, vk: u8) -> Vec<&'static str> {
    let key = vk_name(normalize_rebind_vk(vk));
    CONTROLS.iter().filter(|m| m.key != row && keys_of(m.key).contains(&key)).map(|m| m.label).collect()
}

pub(crate) fn profile() -> Profile {
    match layouts::layout() {
        Layout::Usual => Profile::Darner,
        Layout::Classic => Profile::Classic,
        Layout::Modern => Profile::Modern,
        Layout::Custom => Profile::Custom,
    }
}

pub(crate) fn supports_binding(_: Profile, _: &str) -> bool {
    true
}

pub(crate) fn set_profile(to: Profile) -> Result<PathBuf, String> {
    let to = match to {
        Profile::Darner => Layout::Usual,
        Profile::Classic => Layout::Classic,
        Profile::Modern => Layout::Modern,
        Profile::Custom => return path(),
    };
    SECOND.lock().unwrap_or_else(PoisonError::into_inner).clear();
    layouts::set_layout(to)
}

/// A layout and what differs from it, as a preset has them.
pub(crate) fn apply_keybind_preset(to: Profile, binds: &[(&'static str, String)]) -> Result<(Profile, PathBuf), String> {
    if to != Profile::Custom {
        set_profile(to)?;
    }
    let path = take_over(binds)?;
    Ok((profile(), path))
}

fn take_over(binds: &[(&'static str, String)]) -> Result<PathBuf, String> {
    for (row, text) in binds.iter().filter(|(row, _)| there_is(row)) {
        write(row, &names(text))?;
    }
    path()
}

pub(crate) fn import_controls(c: &ControlsImport) -> Result<PathBuf, String> {
    if let Some(to) = c.profile {
        set_profile(to)?;
    }
    if let Some(to) = c.sensitivity {
        set_sensitivity(to)?;
    }
    if let Some(on) = c.invert_y {
        mnk::set_invert_y(on)?;
    }
    if let Some(mode) = c.vehicle_auto_center {
        mnk::set_vehicle_auto_center_mode(mode)?;
    }
    if let Some(on) = c.keyboard_driving {
        mnk::set_keyboard_driving(on)?;
    }
    if let Some(on) = c.enabled {
        set_live_enabled(on)?;
    }
    for (key, value) in &c.vibration {
        set_vibration_option(key, value)?;
    }
    take_over(&c.binds)
}

pub(crate) fn reset_defaults() -> Result<PathBuf, String> {
    SECOND.lock().unwrap_or_else(PoisonError::into_inner).clear();
    mnk::reset_defaults()
}

fn path() -> Result<PathBuf, String> {
    mnk::bindings_path().ok_or_else(|| "there is no bindings.ini".into())
}

pub(crate) fn controls_path() -> PathBuf {
    mnk::bindings_path().unwrap_or_default()
}

pub(crate) fn controls_mode() -> ControlsMode {
    match std::env::var("LARP_CONTROLS").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "mnk" | "kbm" | "kb" | "mouse" | "keyboard" => ControlsMode::Mnk,
        "pad" | "controller" | "gamepad" | "dualsense" => ControlsMode::Pad,
        _ => ControlsMode::Auto,
    }
}

/// What the player chose for the next start; 2: nothing.
static WANTED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

/// Mouse and keyboard play the game, or will from the next start on.
pub(crate) fn live_enabled() -> bool {
    match WANTED.load(Relaxed) {
        2 => mnk::enabled(),
        wanted => wanted == 1,
    }
}

/// (The program reads it when it begins.)
pub(crate) fn set_live_enabled(on: bool) -> Result<PathBuf, String> {
    let path = keep("enabled", if on { "1" } else { "0" })?;
    WANTED.store(on.into(), Relaxed);
    Ok(path)
}

/// What Darner calls 1 is this many radians for a count of the mouse.
const USUAL_AIM: f32 = 0.0015;
pub(crate) const MIN_SENS: f32 = 0.05;
pub(crate) const MAX_SENS: f32 = 10.0;

pub(crate) fn look_sensitivity() -> f32 {
    mnk::aim_sensitivity() / USUAL_AIM
}

pub(crate) fn set_sensitivity(times: f32) -> Result<PathBuf, String> {
    mnk::set_aim_sensitivity(times.clamp(MIN_SENS, MAX_SENS) * USUAL_AIM)
}

pub(crate) fn look_invert_y() -> bool {
    mnk::invert_y()
}

pub(crate) fn set_invert_y(on: bool) -> Result<PathBuf, String> {
    mnk::set_invert_y(on)
}

pub(crate) fn keyboard_driving_wanted() -> bool {
    mnk::keyboard_driving_setting()
}

pub(crate) fn set_keyboard_driving(on: bool) -> Result<PathBuf, String> {
    mnk::set_keyboard_driving(on)
}

pub(crate) fn vehicle_auto_center_mode() -> AutoCenterMode {
    mnk::vehicle_auto_center_mode()
}

pub(crate) fn set_vehicle_auto_center_mode(mode: AutoCenterMode) -> Result<PathBuf, String> {
    mnk::set_vehicle_auto_center_mode(mode)
}

/// The numbers of an unknown pad's buttons; none: its maker's layout.
pub(crate) fn set_pad_buttons(map: Option<&str>) -> Result<PathBuf, String> {
    pads::set_button_map(map);
    keep("pad_buttons", map.unwrap_or("none"))
}

/// How hard keys press the triggers, or how far a step key changes that.
pub(crate) fn set_strength_option(key: &str, percent: f32) -> Result<PathBuf, String> {
    strength::set(key, percent);
    let now = match key {
        strength::LT_KEY => strength::lt(),
        strength::RT_KEY => strength::rt(),
        _ => strength::step(),
    };
    keep(key, &strength::text(now))
}

pub(crate) fn set_vibration_option(key: &str, value: &str) -> Result<PathBuf, String> {
    if let Some(source) = vibration::source_of(key) {
        let on = vibration::parse_switch(value).ok_or_else(|| format!("{key} = {value}"))?;
        vibration::set_on(source, on);
        return keep(key, if on { "1" } else { "0" });
    }
    if key == vibration::GENTLE_KEY {
        let on = vibration::parse_switch(value).ok_or_else(|| format!("{key} = {value}"))?;
        vibration::set_gentle(on);
        return keep(key, if on { "1" } else { "0" });
    }
    let percent = vibration::parse(key, value).ok_or_else(|| format!("{key} = {value}"))?;
    vibration::set_strength(key, percent);
    keep(key, &vibration::text(percent))
}

// ---- What the wheel, a stick moved by the mouse, and a left click do ----------------------------------------------------------------------------

/// One of [`tequila_input::ways`] that `controls.ini` has.
fn set_way(row: &str, value: &str) -> Result<PathBuf, String> {
    tequila_input::ways::say(row, value);
    keep(row, value)
}

pub(crate) fn wheel_invert() -> bool {
    tequila_input::ways::on("wheel_invert")
}

pub(crate) fn set_wheel_invert(on: bool) -> Result<PathBuf, String> {
    set_way("wheel_invert", if on { "1" } else { "0" })
}

pub(crate) fn linear_look() -> bool {
    tequila_input::ways::on("mouse_linear_look")
}

pub(crate) fn set_linear_look(on: bool) -> Result<PathBuf, String> {
    set_way("mouse_linear_look", if on { "1" } else { "0" })
}

pub(crate) fn lmb_melee() -> LmbMelee {
    use tequila_input::ways::Melee;
    match tequila_input::ways::melee() {
        Melee::Off => LmbMelee::Off,
        Melee::B => LmbMelee::B,
        Melee::X => LmbMelee::X,
        Melee::XAndTrigger => LmbMelee::XAndTrigger,
    }
}

pub(crate) fn set_lmb_melee(to: LmbMelee) -> Result<PathBuf, String> {
    set_way("lmb_melee", to.ini_value())
}

pub(crate) fn controls_changed() {}

// ---- The mouse over the open menu ------------------------------------------------------------------------------------------------------------

pub(crate) fn set_capturing_rebind(on: bool) {
    mnk::set_capturing_rebind(on);
}

pub(crate) fn take_rebind_mouse_vk() -> Option<u8> {
    mnk::take_rebind_mouse_vk()
}

/// A click: where in the window, and how large the window's inside was then.
pub(crate) type MenuClick = ((i32, i32), (i32, i32));

static CLICKS: Mutex<Vec<MenuClick>> = Mutex::new(Vec::new());
static WHEEL: AtomicI32 = AtomicI32::new(0);

/// A click the window heard of. (Of more than anybody can make between two looks the first ones count.)
pub(crate) fn clicked(click: MenuClick) {
    let mut clicks = CLICKS.lock().unwrap_or_else(PoisonError::into_inner);
    if clicks.len() < 8 {
        clicks.push(click);
    }
}

pub(crate) fn wheel(turned: i32) {
    WHEEL.fetch_add(turned, Relaxed);
}

pub(crate) fn take_menu_clicks() -> Vec<MenuClick> {
    std::mem::take(&mut *CLICKS.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(crate) fn clear_menu_clicks() {
    CLICKS.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

/// The whole notches the wheel was turned; what is left of one waits for more.
pub(crate) fn take_menu_wheel() -> i32 {
    const NOTCH: i32 = 120;
    let all = WHEEL.fetch_and(0, Relaxed);
    WHEEL.fetch_add(all % NOTCH, Relaxed);
    all / NOTCH
}

/// How the file writes it when the camera goes back behind the car.
pub(crate) fn auto_center_text(mode: AutoCenterMode) -> &'static str {
    match mode {
        AutoCenterMode::On => "1",
        AutoCenterMode::Auto => "auto",
        AutoCenterMode::Off => "0",
    }
}

impl ControlsImport {
    /// How many values it sets.
    pub(crate) fn count(&self) -> usize {
        [
            self.profile.is_some(),
            self.enabled.is_some(),
            self.sensitivity.is_some(),
            self.invert_y.is_some(),
            self.wheel_invert.is_some(),
            self.vehicle_auto_center.is_some(),
            self.keyboard_driving.is_some(),
            self.lmb_melee.is_some(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count()
            + self.binds.len()
            + self.vibration.len()
    }
}
