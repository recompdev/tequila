//! How busy the processor is.
use tequila_journal::{kinds::ProcessorWork, note, wants};

pub(super) fn asks() -> bool {
    wants::<ProcessorWork>()
}

/// (Nobody knows until some time has gone by.)
pub(super) fn sample(busy: Option<[f32; 2]>) {
    if let Some([game, all]) = busy.map(|busy| busy.map(f64::from)) {
        note!(ProcessorWork { game, all });
    }
}
