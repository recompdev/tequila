//! How far a pad's triggers are pulled when the title sees them pulled whole, for both versions: `LARP_TRIGGER_FULL_AT=100,70` (L2/LT and
//! R2/RT, percent). For a worn trigger that no longer gets to its end, without a remapper beside the title.
use std::sync::LazyLock;

/// What the title sees of both triggers.
pub fn pulled(pulls: [f32; 2]) -> [f32; 2] {
    static ASKED: LazyLock<[f32; 2]> = LazyLock::new(|| asks(std::env::var("LARP_TRIGGER_FULL_AT").ok().as_deref()));
    std::array::from_fn(|n| reaches(pulls[n], ASKED[n]))
}

fn reaches(pull: f32, full_at: f32) -> f32 {
    (pull / full_at).min(1.0)
}

/// One percentage for both, or one for each. Never under a fifth: a touch would be a whole pull.
fn asks(word: Option<&str>) -> [f32; 2] {
    let word = word.unwrap_or_default();
    let (left, right) = word.split_once(',').unwrap_or((word, word));
    [left, right].map(|percent| match percent.trim().parse::<f32>() {
        Ok(percent) if percent.is_finite() && percent > 0.0 => (percent / 100.0).clamp(0.2, 1.0),
        _ => 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worn_trigger_gets_to_its_end() {
        assert_eq!(reaches(0.7, 0.7), 1.0);
        assert_eq!(reaches(0.9, 0.7), 1.0);
        assert!((reaches(0.35, 0.7) - 0.5).abs() < 1e-6);
        assert_eq!(reaches(0.0, 0.3), 0.0);
        // Nothing asked for: to the bit what the pad says.
        for pull in [0.0, 0.1, 0.337, 1.0f32] {
            assert_eq!(reaches(pull, 1.0).to_bits(), pull.to_bits());
        }
    }

    #[test]
    fn each_trigger_has_its_own_and_nonsense_changes_nothing() {
        assert_eq!(asks(Some("100,70")), [1.0, 0.7]);
        assert_eq!(asks(Some(" 50 , 100 ")), [0.5, 1.0]);
        assert_eq!(asks(Some("80")), [0.8, 0.8]);
        for word in [None, Some(""), Some("x"), Some("0,0"), Some("-5,500"), Some("NaN,inf")] {
            assert_eq!(asks(word), [1.0; 2], "{word:?}");
        }
        // No trigger so short that a touch is a whole pull.
        assert_eq!(asks(Some("5,100")), [0.2, 1.0]);
    }
}
