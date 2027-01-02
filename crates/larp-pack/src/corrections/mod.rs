// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What single programs of the game need on a PC and do not say: twelve corrections, and two options that give another picture.
//!
//! They change a clean program of `tequila-ssa-decompiler`: [`tune`] is what a backend that goes through it ([`crate::pack_dedup::Ssa`]) gives to
//! `engine::Request::tune`. What the pack's own translation takes of them stands in [`crate::eh_tuning_rows`], where nothing of a program's bindings
//! may change.
//!
//! * **Corrections** run unless [`SWITCH`] leaves them out. A program with the digest and not the form is an error by the row's name.
//! * **Options** run only for whoever asks: [`MOVING_LIGHT`] and [`STEADY_HALOS`]. Without the form the program stays as it is.
//!
//! Some rows change what one program writes and another reads ([`Row::together`]): they are right only where all of them are changed, also those the
//! renderer has a program of its own for. Nothing may take a part of these.

use tequila_ssa_decompiler::clean::Clean;
use tequila_ssa_decompiler::read::container;

#[cfg(test)]
mod containers;
mod cutout_shadows;
mod drop_fade;
mod fog_lamps;
mod lamp_tiles;
mod light_texels;
mod moving_light;
mod probe_depths;
mod probe_rays;
mod programs;
mod ray_records;
mod skin_tiles;
mod steady_halos;
#[cfg(test)]
mod tests;
mod turned_probes;
mod untraced_neighbours;
mod water_texel;

// The pieces the decompiler's own tests build and run programs with.
#[cfg(test)]
#[path = "../../../tequila-ssa-decompiler/tests/common/build.rs"]
#[allow(dead_code, reason = "shared with the decompiler's tests")]
mod build;
#[cfg(test)]
#[path = "../../../tequila-ssa-decompiler/tests/common/compute.rs"]
#[allow(dead_code, reason = "shared with the decompiler's tests")]
pub(crate) mod compute;
#[cfg(test)]
#[path = "../../../tequila-ssa-decompiler/tests/common/run.rs"]
#[allow(dead_code, reason = "shared with the decompiler's tests")]
mod run;

/// `0` (`off`, `none`, `false`): no correction. Or names with a `-` before them and commas between, for those to leave out: `-skin-tiles`.
pub const SWITCH: &str = "LARP_PACK_CORRECTIONS";
/// `1` (`on`, `true`): less of a pattern in the fog of lights that move.
pub const MOVING_LIGHT: &str = "LARP_PACK_MOVING_LIGHT";
/// `1` (`on`, `true`): halos of lamps that do not blink where the lamp's own parts hide its light.
pub const STEADY_HALOS: &str = "LARP_PACK_STEADY_HALOS";

/// A change of single programs.
pub(crate) struct Row {
    /// What the switch and an error call it; it stays.
    pub(crate) name: &'static str,
    /// Whether the program had the form, in as many places as it has to, and was changed.
    run: fn(&mut Clean) -> bool,
    /// The digests their containers carry.
    programs: &'static [[u8; 16]],
    /// Rows with the same word are right only all together, with every program of each.
    pub(crate) together: Option<&'static str>,
}

const fn row(name: &'static str, run: fn(&mut Clean) -> bool, programs: &'static [[u8; 16]]) -> Row {
    Row { name, run, programs, together: None }
}

const fn shared(name: &'static str, run: fn(&mut Clean) -> bool, programs: &'static [[u8; 16]], together: &'static str) -> Row {
    Row { name, run, programs, together: Some(together) }
}

pub(crate) const CORRECTIONS: [Row; 13] = [
    // Every program that writes or reads the records of the traced reflections.
    shared("ray-records", ray_records::repair, &programs::RAY_RECORDS, "the records of rays"),
    // The lists of lamps by tiles of 32 pixels, and the fog that gathers the lamps along the view out of them.
    shared("lamp-tiles", lamp_tiles::repair, &programs::LAMP_TILES, "the tiles of lamps"),
    shared("fog-lamp-tiles", fog_lamps::repair, &programs::FOG_LAMP_TILES, "the tiles of lamps"),
    // The five that gather the light under skin.
    row("skin-tiles", skin_tiles::repair, &programs::SKIN_TILES),
    // What puts the probes of the bounced light on the picture, and what counts their rays.
    row("probe-depths", probe_depths::repair, &programs::PROBE_DEPTHS),
    // The lists of the rays of those probes, and every program that lights what such a ray hit.
    shared("probe-rays", probe_rays::list, &probe_rays::LISTS, "the lists of rays"),
    shared("probe-hits", probe_rays::hit, &probe_rays::HITS, "the lists of rays"),
    // What makes the smaller squares and the sums of a probe of the light cache.
    row("light-texels", light_texels::repair, &programs::LIGHT_TEXELS),
    // The resolve of traced reflections on water.
    row("untraced-neighbours", untraced_neighbours::repair, &programs::UNTRACED_NEIGHBOURS),
    // The sun's traced shadows at High.
    row("cutout-shadows", cutout_shadows::repair, &programs::CUTOUT_SHADOWS),
    // What keeps the drops of the rain on what is wet.
    row("drop-fade", drop_fade::repair, &programs::DROP_FADE),
    // What lights a probe of the screen from the four of the frame around it.
    row("turned-probes", turned_probes::repair, &programs::TURNED_PROBES),
    // What makes the maps of the simulated water out of its cells, and what looks its height up in them.
    row("water-texel", water_texel::repair, &programs::WATER_TEXEL),
];

/// With the variable that asks for each.
pub(crate) const OPTIONS: [(Row, &str); 2] = [
    // The two that put the fog together out of the texels marched now and before.
    (row("moving-light", moving_light::follow, &programs::MOVING_LIGHT), MOVING_LIGHT),
    // What places the halo of a lamp and asks how much of its light is seen.
    (row("steady-halos", steady_halos::nearer, &programs::STEADY_HALOS), STEADY_HALOS),
];

/// Which of them run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked(u32);

impl Asked {
    /// As a pack is made where nobody says anything.
    pub const USUAL: Asked = Asked((1 << CORRECTIONS.len()) - 1);
    pub const ALL: Asked = Asked((1 << (CORRECTIONS.len() + OPTIONS.len())) - 1);
    pub const NONE: Asked = Asked(0);

    /// What the variables of the environment ask for, each by `of`. A word nobody knows leaves the usual.
    pub fn of(of: impl Fn(&str) -> Option<String>) -> Asked {
        let mut all = Asked::USUAL.0;
        for word in of(SWITCH).unwrap_or_default().to_ascii_lowercase().split(',').map(str::trim) {
            if ["0", "off", "none", "false"].contains(&word) {
                all = 0;
            }
            if let Some(n) = word.strip_prefix('-').and_then(|name| CORRECTIONS.iter().position(|r| r.name == name)) {
                // (Half of what belongs together is worse than none of it.)
                let with = |r: &Row| r.name == CORRECTIONS[n].name || (r.together.is_some() && r.together == CORRECTIONS[n].together);
                CORRECTIONS.iter().enumerate().filter(|(_, r)| with(r)).for_each(|(n, _)| all &= !(1 << n));
            }
        }
        for (n, (_, switch)) in OPTIONS.iter().enumerate() {
            let on = of(switch).is_some_and(|v| ["1", "on", "true"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)));
            all |= u32::from(on) << (CORRECTIONS.len() + n);
        }
        Asked(all)
    }

    pub fn of_environment() -> Asked {
        static ASKED: std::sync::OnceLock<Asked> = std::sync::OnceLock::new();
        *ASKED.get_or_init(|| Asked::of(|name| std::env::var(name).ok()))
    }

    /// Whether the row called `name` runs.
    pub fn has(self, name: &str) -> bool {
        rows().enumerate().any(|(n, (row, _))| row.name == name && self.0 >> n & 1 != 0)
    }
}

/// Every row, and whether it is an option.
fn rows() -> impl Iterator<Item = (&'static Row, bool)> {
    const C: &[Row] = &CORRECTIONS;
    const O: &[(Row, &str)] = &OPTIONS;
    C.iter().map(|r| (r, false)).chain(O.iter().map(|(r, _)| (r, true)))
}

/// Changes the finished clean program of `container` where a row that `asked` has is for it, and names those that did. An error is a correction that
/// did not find its form: the program is not the one the row was written for, and has to come from elsewhere.
pub fn tune(container: &[u8], p: &mut Clean, asked: Asked) -> Result<Vec<&'static str>, String> {
    let digest = container::digest(container).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    for (row, option) in rows().filter(|(row, _)| row.programs.contains(&digest) && asked.has(row.name)) {
        if (row.run)(p) {
            done.push(row.name);
        } else if !option {
            return Err(format!("{}: the program has another form", row.name));
        }
    }
    Ok(done)
}

/// The containers, by their BLAKE3, of the row called `name`.
#[cfg(test)]
pub(crate) fn containers_of(name: &str) -> impl Iterator<Item = &'static [u8; 32]> + '_ {
    let of = move |digest: &[u8; 16]| rows().any(|(row, _)| row.name == name && row.programs.contains(digest));
    containers::CONTAINERS.iter().filter(move |(digest, _)| of(digest)).map(|(_, whole)| whole)
}
