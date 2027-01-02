//! What the journal is about.

macro_rules! areas {
    ($($(#[$doc:meta])* $number:literal $name:ident $said:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Area { $($(#[$doc])* $name = $number,)* }

        impl Area {
            /// All of them.
            pub const ALL: &[Area] = &[$(Area::$name),*];

            /// Its name in files and options.
            pub const fn name(self) -> &'static str {
                match self { $(Area::$name => $said),* }
            }
        }
    };
}

// (A number is never used for anything else, and there is room for sixteen: `journal::Wanted`.)
areas! {
    /// What every journal has, whatever is chosen: frames, where the player was, the journal itself.
    0 Always "always",
    1 Picture "picture",
    2 Vram "vram",
    3 Card "card",
    4 Processor "processor",
    5 Ram "ram",
    6 Ssd "ssd",
    7 Shaders "shaders",
    8 World "world",
}

impl Area {
    pub fn named(name: &str) -> Option<Area> {
        Area::ALL.iter().copied().find(|area| area.name().eq_ignore_ascii_case(name.trim()))
    }
}

#[test]
fn every_area_has_a_number_and_a_name_of_its_own() {
    for (i, a) in Area::ALL.iter().enumerate() {
        assert!((*a as usize) < 16);
        assert!(Area::ALL[i + 1..].iter().all(|b| *a as usize != *b as usize && a.name() != b.name()));
        assert_eq!(Area::named(&a.name().to_uppercase()), Some(*a));
    }
    assert_eq!(Area::named("sound"), None);
}
