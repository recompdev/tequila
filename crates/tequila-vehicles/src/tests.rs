use crate::catalog::{Catalog, Metadata};
use crate::keys::{fragment, joaat};
use crate::register::{self, SPEC, VEHICLE};
use anyhow::Result;

fn registration(id: &str) -> Vec<u8> {
    let mut data = b"S21REG01".to_vec();
    for value in [3u32, 2, 0, 0] {
        data.extend(value.to_le_bytes());
    }
    let mut spec = vec![0; 32];
    spec[8..12].copy_from_slice(&joaat(&format!("{id}_base_spec")).to_le_bytes());
    spec[20..24].copy_from_slice(&17u32.to_le_bytes());
    spec[24..32].copy_from_slice(&fragment(id).to_le_bytes());
    let mut name = id.as_bytes().to_vec();
    name.resize(16, 0);
    for (ty, bytes) in [(16u32, name), (SPEC, spec), (VEHICLE, vec![0; 192])] {
        data.extend(ty.to_le_bytes());
        data.extend((bytes.len() as u32).to_le_bytes());
        data.extend(bytes);
    }
    for n in [1u32, 0, 2, 0] {
        data.extend(n.to_le_bytes());
    }
    data
}

#[test]
fn independent_keys_without_overwriting_the_donor() -> Result<()> {
    let mut catalog = Catalog::default();
    catalog.add("sample".to_owned(), 17, fragment("sample"))?;
    let mut identities = Vec::new();
    for id in ["demo1", "demo2"] {
        let input = registration(id);
        let parsed = register::parse(&input, id, fragment(id))?;
        let car = catalog.bind(id, Metadata::default(), &parsed, None)?;
        assert_eq!(car.template, "sample");
        assert_ne!(car.identity.item, parsed.item);
        let mut clone = input.clone();
        parsed.assign(&mut clone, car.identity.item, car.display, car.make)?;
        assert_eq!(
            register::parse(&clone, id, fragment(id))?.item,
            car.identity.item
        );
        assert_eq!(register::parse(&input, id, fragment(id))?.item, 17);
        assert!(
            catalog
                .bind(id, Metadata::default(), &parsed, None)
                .is_err()
        );
        identities.push(car.identity);
    }
    assert_ne!(identities[0].item, identities[1].item);
    assert_ne!(identities[0].fragment, identities[1].fragment);
    assert_ne!(identities[0].spawn, identities[1].spawn);
    assert_ne!(identities[0].spec, identities[1].spec);
    assert_eq!(catalog.stock["sample"], (17, fragment("sample")));
    Ok(())
}

#[test]
fn refuses_truncated_and_foreign_registrations() {
    let data = registration("demo");
    for n in 0..data.len() {
        assert!(register::parse(&data[..n], "demo", fragment("demo")).is_err());
    }
    assert!(register::parse(&data, "demo", fragment("other")).is_err());
    assert!(register::parse(&data, "other", fragment("demo")).is_err());
}

#[test]
fn rejects_ambiguous_template_and_stock_names() -> Result<()> {
    let mut catalog = Catalog::default();
    catalog.add("sample".into(), 17, fragment("sample"))?;
    catalog.add("variant".into(), 17, fragment("variant"))?;
    let reg = register::parse(&registration("demo"), "demo", fragment("demo"))?;
    assert!(
        catalog
            .bind("demo", Metadata::default(), &reg, None)
            .is_err()
    );
    assert!(
        catalog
            .bind("sample", Metadata::default(), &reg, None)
            .is_err()
    );
    let named = catalog.bind("demo", Metadata::default(), &reg, Some(fragment("variant")))?;
    assert_eq!(named.template, "variant");
    Ok(())
}

#[test]
fn rejects_invalid_stock_before_reading_offsets() {
    assert!(crate::master::catalog(&[]).is_err());
    assert!(crate::Fleet::default().merge(&[0; 128]).is_err());
}
