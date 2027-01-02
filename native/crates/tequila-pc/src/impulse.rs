//! The player's vehicle for the motors in an Xbox pad's triggers ([`tequila_input::impulse`]), read after each of the game's script updates by six of
//! its script functions. (Darner's `impulse.rs`, GPL-3.0-or-later.)

use tequila_input::impulse::{self, Vehicle};

use crate::scripthook::{self, Native};

const PLAYER_PED_ID: Native = Native { rva: 0x450_4480, hash: 0x6471_f11f_f69d_8a77 };
const GET_VEHICLE_PED_IS_IN: Native = Native { rva: 0x4bf_5050, hash: 0xe5d1_5782_9f6b_52fe };
const GET_ENTITY_SPEED: Native = Native { rva: 0x3c0_a900, hash: 0x5acc_207e_0494_5aef };
const GET_ENTITY_SPEED_VECTOR: Native = Native { rva: 0x3c0_a880, hash: 0x95be_623a_0d24_f67e };
const IS_ENTITY_IN_AIR: Native = Native { rva: 0x3c0_ded0, hash: 0xb68d_ff49_7791_c813 };
const GET_VEHICLE_ENGINE_HEALTH: Native = Native { rva: 0x4a8_65d0, hash: 0xbc4d_df7e_6f24_0053 };

const NATIVES: [Native; 6] =
    [PLAYER_PED_ID, GET_VEHICLE_PED_IS_IN, GET_ENTITY_SPEED, GET_ENTITY_SPEED_VECTOR, IS_ENTITY_IN_AIR, GET_VEHICLE_ENGINE_HEALTH];

/// The script functions that tell of hits and doors ([`larp_triggers::knocks`]).
const KNOCKS: [Native; larp_triggers::knocks::NATIVES.len()] = {
    let mut all = [Native { rva: 0, hash: 0 }; larp_triggers::knocks::NATIVES.len()];
    let mut n = 0;
    while n < all.len() {
        (all[n].rva, all[n].hash) = larp_triggers::knocks::NATIVES[n];
        n += 1;
    }
    all
};

/// After [`scripthook::install`].
pub(crate) fn install() {
    if !impulse::enabled() && !larp_triggers::asked() {
        return;
    }
    if !scripthook::check(&NATIVES) {
        tracing::warn!("impulse triggers: the script update is not hooked or a script function is not where it should be; no feedback of the vehicle");
        return;
    }
    larp_triggers::knocks::known(larp_triggers::knocks::on() && scripthook::check(&KNOCKS));
    scripthook::each_update(turn);
    tracing::info!("impulse triggers: the vehicle is read after each script update");
}

fn turn() {
    // SAFETY: on the script thread, after its update.
    unsafe { impulse::for_trigger_style(scripthook::base()) };
    // SAFETY: on the script thread, after its update; it asks only if the functions were found.
    larp_triggers::knocks::turn(|what, asked| unsafe { scripthook::call(KNOCKS[what], asked) });
    if impulse::wants_vehicle() {
        // SAFETY: on the script thread, after its update; the functions were checked in `install`.
        unsafe { impulse::vehicle(scripthook::base(), vehicle()) };
    }
}

fn low(word: u64) -> f32 {
    f32::from_bits(word as u32)
}

/// # Safety
/// As [`turn`]'s.
unsafe fn vehicle() -> Option<Vehicle> {
    // SAFETY: the caller's promise; a handle of the game's is two words.
    unsafe {
        let [a, b, ..] = scripthook::call(PLAYER_PED_ID, &[]);
        if (a, b) == (0, 0) {
            return None;
        }
        let [a, b, ..] = scripthook::call(GET_VEHICLE_PED_IS_IN, &[a, b, 0]);
        if (a, b) == (0, 0) {
            return None;
        }
        let health = low(scripthook::call(GET_VEHICLE_ENGINE_HEALTH, &[a, b])[0]);
        let local = scripthook::call(GET_ENTITY_SPEED_VECTOR, &[a, b, 1]);
        Some(Vehicle {
            airborne: scripthook::call(IS_ENTITY_IN_AIR, &[a, b])[0] & 0xff != 0,
            speed: low(scripthook::call(GET_ENTITY_SPEED, &[a, b])[0]),
            local: [low(local[0]), low(local[0] >> 32), low(local[1])],
            // The game counts to 1000; 1 or below is taken as 0 to 1.
            engine_health: if health > 1.0 { health / 1000.0 } else { health },
        })
    }
}
