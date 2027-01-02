//! Save compatibility ledger. The title owns all purchase and ownership
//! records. We never infer an owner's inventory or edit a save.
use crate::{Fleet, Identity, Vehicle};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    identity: Identity,
    display: u32,
    make: u32,
    template: String,
}

impl From<&Vehicle> for Binding {
    fn from(v: &Vehicle) -> Self {
        Self {
            identity: v.identity.clone(),
            display: v.display,
            make: v.make,
            template: v.template.clone(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    version: u32,
    vehicles: BTreeMap<String, Binding>,
}
impl Fleet {
    pub fn ledger(&self) -> Ledger {
        Ledger {
            version: 1,
            vehicles: self
                .cars
                .iter()
                .map(|(id, car)| (id.clone(), Binding::from(&car.vehicle)))
                .collect(),
        }
    }
}

impl Ledger {
    pub fn compatible_with(&self, old: &Self) -> Result<()> {
        ensure!(
            old.version == 1 && self.version == 1,
            "unrecognized vehicle ledger version"
        );
        for (id, previous) in &old.vehicles {
            let current = self.vehicles.get(id).with_context(|| {
                format!("Missing vehicle {id}. Restore its package before loading this profile.")
            })?;
            ensure!(
                previous == current,
                "Vehicle identity changed for {id}. Restore the original package before loading this profile."
            );
        }
        Ok(())
    }

    pub fn check(&self, path: &Path) -> Result<()> {
        if path.try_exists()? {
            self.compatible_with(&serde_json::from_slice(&crate::package::file(
                path,
                4 * 1024 * 1024,
            )?)?)?;
        }
        Ok(())
    }

    /// Called after successful preparation, immediately before title startup.
    /// Do not take a new snapshot on a CLI check or on a failed compilation.
    pub fn commit(&self, path: &Path) -> Result<()> {
        let parent = path.parent().context("missing profile root")?;
        fs::create_dir_all(parent)?;
        crate::package::plain(parent, true)?;
        let _lock = crate::lock::acquire(&parent.join("vehicles.lock"))
            .context("another vehicle launch is in progress")?;
        self.check(path)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if path.try_exists()? && crate::package::file(path, 4 * 1024 * 1024)? == bytes {
            return Ok(());
        }
        let tmp = parent.join(format!(
            "vehicles-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut out = fs::File::create_new(&tmp)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        drop(out);
        fs::rename(tmp, path)?;
        Ok(())
    }
}

#[test]
fn save_identity_cannot_disappear_or_be_rebound() -> Result<()> {
    let v = Vehicle {
        id: "demo".into(),
        name: "Example".into(),
        manufacturer: String::new(),
        identity: Identity {
            spawn: 1,
            fragment: 2,
            item: 3,
            spec: 4,
        },
        display: 5,
        make: 6,
        template: "base".into(),
        requires: Vec::new(),
    };
    let mut first = Fleet::default().ledger();
    first.vehicles.insert(v.id.clone(), Binding::from(&v));
    let bytes = serde_json::to_vec(&first)?;
    let old = serde_json::from_slice(&bytes)?;
    let mut next = Fleet::default().ledger();
    assert!(next.compatible_with(&old).is_err());
    let mut changed = v.clone();
    changed.identity.spec ^= 1;
    next.vehicles.insert(v.id.clone(), Binding::from(&changed));
    assert!(next.compatible_with(&old).is_err());
    let mut restored = v.clone();
    restored.name = "Renamed".into();
    next.vehicles.insert(v.id.clone(), Binding::from(&restored));
    next.compatible_with(&old)?;
    Ok(())
}
