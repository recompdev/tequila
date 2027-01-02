//! What a number in a record is. A file says it of every field, so whoever reads it need not know this program.

/// A whole number nobody knew.
pub const UNKNOWN: u64 = u64::MAX;

/// The number, or that nobody knows it.
pub fn known(value: Option<u64>) -> u64 {
    value.unwrap_or(UNKNOWN)
}

/// The same for a number with a fraction.
pub fn known_part(value: Option<f64>) -> f64 {
    value.filter(|v| v.is_finite()).unwrap_or(f64::NAN)
}

/// How a field's 64 bits are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Whole,
    Fraction,
}

/// A field's type in [`crate::kinds`].
pub trait Unit {
    type Value: Copy;
    const NAME: &'static str;
    const FORM: Form;
    fn bits(value: Self::Value) -> u64;
}

macro_rules! units {
    ($($(#[$doc:meta])* $name:ident $said:literal $form:ident,)*) => {
        $($(#[$doc])* pub enum $name {}
        impl Unit for $name {
            type Value = units!(@value $form);
            const NAME: &'static str = $said;
            const FORM: Form = Form::$form;
            fn bits(value: Self::Value) -> u64 { units!(@bits $form value) }
        })*
    };
    (@value Whole) => { u64 };
    (@value Fraction) => { f64 };
    (@bits Whole $v:ident) => { $v };
    (@bits Fraction $v:ident) => { $v.to_bits() };
}

units! {
    /// How many there are now.
    Count "count" Whole,
    /// How many there have been since the start: it only grows.
    Total "total" Whole,
    /// The number that something has.
    Number "number" Whole,
    Bytes "bytes" Whole,
    /// Bytes since the start.
    TotalBytes "total-bytes" Whole,
    /// Nanoseconds.
    Time "ns" Whole,
    /// Nanoseconds since the start, of all threads together.
    TotalTime "total-ns" Whole,
    /// What held a frame up: the file's list `held` has the names.
    Held "held" Whole,
    Percent "percent" Fraction,
    Metres "m" Fraction,
    MetresPerSecond "m/s" Fraction,
    Celsius "celsius" Fraction,
    Watts "W" Fraction,
    Megahertz "MHz" Fraction,
    /// How large something is on the screen, from top to bottom.
    Pixels "pixels" Fraction,
    /// What a thing is seen in: the file's list `view` has the names.
    View "view" Whole,
    /// How finely a thing is drawn: the file's list `detail` has the names.
    Detail "detail" Whole,
    /// How large the map of a lamp's shadow is: the file's list `shadow` has the names.
    ShadowSize "shadow" Whole,
    /// How a texture stands to what is wanted of it: the file's list `texture` has the names.
    TextureState "texture" Whole,
    /// Whether memory could go: the file's list `answer` has the names.
    Answer "answer" Whole,
    /// What a frame does with a texture first: the file's list `begins` has the names.
    Begins "begins" Whole,
    /// Who made memory: the file's list `maker` has the names.
    Maker "maker" Whole,
    /// Why two things cannot have the same memory: the file's list `why` has the names.
    Why "why" Whole,
    /// What a buffer is for, as the engine says: the file's list `group` has the names.
    Group "group" Whole,
    /// What bytes are used for: the file's list `use` has the names.
    Use "use" Whole,
    /// What a thread is for: the file's list `role` has the names.
    Role "role" Whole,
    /// Whether a thread runs, or what it waits for: the file's list `standing` has the names.
    Standing "standing" Whole,
    /// Which of the PC's other programs, by their kind: the file's list `program` has the names.
    Program "program" Whole,
    /// Where a program for the card came from: the file's list `source` has the names.
    Source "source" Whole,
    /// What holds the card's clock down, a bit for each name of the file's list `slowed`, the lowest for the first.
    Slowed "slowed" Whole,
    /// What sort of thing of the world it is: the file's list `thing` has the names.
    Thing "thing" Whole,
    /// Why the upscaler lost what it knew of the pictures before: the file's list `lost` has the names.
    Lost "lost" Whole,
    /// Whether pictures are generated, or why not: the file's list `generates` has the names.
    Generates "generates" Whole,
    /// What became of a thing in the picture: the file's list `became` has the names.
    Became "became" Whole,
    /// What the card is given: the file's list `work` has the names.
    Work "work" Whole,
    /// Which part of the journal: the file's list `part` has the names.
    OwnPart "part" Whole,
    /// Whether a thing is in the reflections, or why not: the file's list `mirrored` has the names.
    Mirrored "mirrored" Whole,
}

/// The form of a unit by its name in a file: `u` and `f` stand beside it there.
impl Form {
    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Form::Whole => "u",
            Form::Fraction => "f",
        }
    }

    pub(crate) fn of(letter: &str) -> Option<Form> {
        [Form::Whole, Form::Fraction].into_iter().find(|form| form.letter() == letter)
    }
}
