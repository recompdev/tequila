//! Who makes the card's memory, for the journal.
use super::*;

/// The bytes and pieces each library has now: on the card, and beside it. `None`: nobody writes that down.
pub(crate) fn makers() -> Option<Vec<(Arc<str>, [[u64; 2]; 2])>> {
    // (Who a place belongs to is looked up once, and while others can go on making things.)
    let new: Vec<_> = books()?.by.iter().enumerate().filter(|(_, by)| by.library.is_none()).map(|(n, by)| (n, by.callers.clone())).collect();
    let named: Vec<_> = new.into_iter().map(|(n, callers)| (n, Arc::<str>::from(library(&callers)))).collect();
    let mut b = books()?;
    named.into_iter().for_each(|(n, name)| b.by[n].library = Some(name));
    let mut all: HashMap<Arc<str>, [[u64; 2]; 2]> = HashMap::new();
    for by in &b.by {
        let Some(name) = &by.library else { continue };
        let sums = all.entry(name.clone()).or_default();
        for (sum, now) in sums.iter_mut().zip(by.now) {
            *sum = [sum[0] + now.bytes, sum[1] + now.pieces];
        }
    }
    Some(all.into_iter().collect())
}
