//! Keep stock names and identity keys separate from the mutable set of claims.
use crate::keys::{fragment, joaat};
use crate::{package::Package, register::Registration};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Metadata {
    pub resources: Option<Package>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub template: Option<String>,
    #[serde(default)]
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub spawn: u32,
    pub fragment: u64,
    pub item: u32,
    pub spec: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Vehicle {
    pub id: String,
    pub identity: Identity,
    pub name: String,
    pub manufacturer: String,
    pub display: u32,
    pub make: u32,
    pub template: String,
    pub requires: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub stock: BTreeMap<String, (u32, u64)>,
    pub claimed: BTreeSet<u32>,
    pub fragments: BTreeSet<u64>,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 15
        && !id.starts_with('_')
        && id.bytes().any(|b| b.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn text(value: String) -> Result<String> {
    ensure!(
        !value.is_empty()
            && value.len() <= 120
            && value.trim() == value
            && !value.chars().any(char::is_control),
        "invalid display text"
    );
    Ok(value)
}

impl Catalog {
    pub(crate) fn add(&mut self, name: String, item: u32, asset: u64) -> Result<()> {
        self.claimed.insert(joaat(&name));
        self.fragments.insert(fragment(&name));
        ensure!(
            self.stock.insert(name, (item, asset)).is_none(),
            "duplicate stock model"
        );
        Ok(())
    }

    pub(crate) fn bind(
        &mut self,
        id: &str,
        meta: Metadata,
        reg: &Registration,
        like: Option<u64>,
    ) -> Result<Vehicle> {
        ensure!(
            valid_id(id) && !self.stock.contains_key(id),
            "invalid or stock vehicle name {id}"
        );
        if let Some(declared) = meta.id.as_deref() {
            ensure!(declared == id, "vehicle.json id mismatch");
        }
        let template = match meta.template {
            Some(name) => {
                ensure!(
                    self.stock.contains_key(&name),
                    "unknown stock template {name}"
                );
                name
            }
            None => {
                let mut candidates = self
                    .stock
                    .iter()
                    .filter(|(_, (_, asset))| Some(*asset) == like);
                let donor = if let Some(found) = candidates.next() {
                    ensure!(
                        candidates.next().is_none(),
                        "ambiguous template for {id}. Specify template in vehicle.json"
                    );
                    found.0
                } else {
                    let mut items = self.stock.iter().filter(|(_, (item, _))| *item == reg.item);
                    let found = items
                        .next()
                        .context("no stock donor. Specify template in vehicle.json")?;
                    ensure!(
                        items.next().is_none(),
                        "ambiguous template for {id}. Specify template in vehicle.json"
                    );
                    found.0
                };
                donor.clone()
            }
        };
        // Packages exported from a stock template can carry its inventory key.
        // Allocate an independent key without changing the donor record.
        let item = if self.stock.values().any(|&(item, _)| item == reg.item) {
            joaat(&format!("addon_{id}_item"))
        } else {
            reg.item
        };
        let identity = Identity {
            spawn: joaat(id),
            fragment: fragment(id),
            item,
            spec: reg.spec,
        };
        let display = joaat(&format!("vehicle_{id}_display"));
        let make = joaat(&format!("vehicle_{id}_make"));
        for key in [identity.spawn, identity.item, identity.spec, display, make] {
            ensure!(
                key != 0 && self.claimed.insert(key),
                "stock or duplicate vehicle key {key:08x} for {id}"
            );
        }
        ensure!(
            identity.fragment != 0 && self.fragments.insert(identity.fragment),
            "duplicate vehicle model {id}"
        );
        ensure!(
            meta.requires.len() <= 256 && meta.requires.iter().all(|x| valid_id(x)),
            "invalid requirements for {id}"
        );
        Ok(Vehicle {
            id: id.to_owned(),
            identity,
            display,
            make,
            template,
            name: text(meta.name.unwrap_or_else(|| id.to_owned()))?,
            manufacturer: meta.manufacturer.map(text).transpose()?.unwrap_or_default(),
            requires: meta.requires,
        })
    }
}
