//! Check packages before starting either backend. The native child and the
//! Classic process must both see the loose files before loading their mods.
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use tequila_vehicles::{Fleet, MenuIndex, Mount};

fn runtime() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .context("missing Tequila directory")?
        .to_owned())
}

fn paths(root: &Path) -> (PathBuf, PathBuf) {
    let path = |var: &str, default: &str| {
        std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join(default))
    };
    (
        path("TEQUILA_VEHICLES", "vehicles"),
        path("TEQUILA_VEHICLE_STOCK", "vehicle-base"),
    )
}

fn ledger(cfg: &larp_core::Config) -> PathBuf {
    cfg.data_dir.join("tequila-vehicles/identities.json")
}

pub(super) fn inspect(
    directory: Option<PathBuf>,
    stock: Option<PathBuf>,
    prepare: bool,
    output: Option<PathBuf>,
) -> Result<()> {
    let defaults = paths(&runtime()?);
    let directory = directory.unwrap_or(defaults.0);
    let stock = stock.unwrap_or(defaults.1);
    let fleet = Fleet::scan(&directory, &stock)?;
    let cfg = larp_core::Config::load()?;
    fleet.ledger().check(&ledger(&cfg))?;
    if fleet.is_empty() {
        println!("No enabled vehicle packages.");
        return Ok(());
    }
    let built = fleet.compile(&stock)?;
    println!(
        "{} stock vehicles, {} add-ons, {} combined",
        built.models - fleet.len(),
        fleet.len(),
        built.models
    );
    if prepare {
        let cache = match output {
            Some(dir) => dir,
            None => cfg.cache_subdir("vehicles")?,
        };
        println!("Prepared {}", built.prepare(&cache)?.display());
    }
    Ok(())
}

pub(super) fn start() -> Result<Option<(Mount, Option<MenuIndex>)>> {
    let root = runtime()?;
    let (directory, stock) = paths(&root);
    let cfg = larp_core::Config::load()?;
    let saved = ledger(&cfg);
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    Mount::recover(&root)?;
    if let Some(local) = local.as_deref() {
        MenuIndex::recover(local)?;
    }
    // Honor the mod manager's off switch before touching any packages. A
    // profile that used add-ons still needs its normal compatibility check.
    if larp_modman::env_off()
        || larp_modman::is_all_off(&root.join("mods"))
        || larp_modman::is_all_off(&root.join("native/mods"))
        || std::env::var_os("LARP_MODS_DIR")
            .filter(|dir| !dir.is_empty())
            .is_some_and(|dir| larp_modman::is_all_off(Path::new(&dir)))
    {
        Fleet::default()
            .ledger()
            .check(&saved)
            .context("Mods are disabled. Re-enable them to use this vehicle profile")?;
        return Ok(None);
    }
    let fleet = if directory.try_exists()?
        || std::env::var_os("TEQUILA_VEHICLES").is_some_and(|s| !s.is_empty())
    {
        Fleet::scan_with_report(&directory, &stock, |msg| tracing::info!("{msg}"))?
    } else {
        Fleet::default()
    };
    let identities = fleet.ledger();
    identities.check(&saved)?;
    if fleet.is_empty() {
        return Ok(None);
    }
    ensure!(
        root.join("vise_core.dll").is_file() && root.join("plugins/vise-vfs.asi").is_file(),
        "standalone vehicles need VISE Core and its loose-file plugin vise-vfs.asi"
    );
    let built = fleet.compile(&stock)?;
    let cache = cfg.cache_subdir("vehicles")?;
    let path = built.prepare(&cache)?;
    let mounted = built.mount(&path, &root)?;
    let index = if root.join("plugins/vise-menu.asi").is_file()
        || root.join("plugins/vise-luau.asi").is_file()
    {
        let dir = local
            .as_deref()
            .context("VISE needs LOCALAPPDATA for its add-on index")?;
        Some(fleet.menu_index(dir).context("publishing VISE add-ons")?)
    } else {
        None
    };
    identities.commit(&saved)?;
    tracing::info!(addons=fleet.len(),models=built.models,vise_index=index.is_some(),generation=%built.key(),"mounted standalone vehicles");
    Ok(Some((mounted, index)))
}
