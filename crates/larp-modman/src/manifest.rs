//! `tequila.mod.json`, schema 2: what a package says about itself, and whether a set of packages fits together. Reading one runs and loads nothing.
//! Std only, with its own small JSON reader.
//!
//! ```json
//! {
//!   "schema": 2,
//!   "id": "example",
//!   "name": "Example",
//!   "version": "1.0.0",
//!   "engines": ["classic", "native"],
//!   "game": { "images": ["<64 hex digits: SHA-256 of a supported image>"] },
//!   "files": [{ "path": "example.asi", "role": "native-mod" }],
//!   "requires": ["host-id", { "id": "other", "reason": "why" }],
//!   "conflicts": ["old-example"],
//!   "provides": ["menu", { "name": "overlay-api", "exclusive": false }],
//!   "load": { "after": ["another"] },
//!   "hooks": [{ "image": "<64 hex digits>", "rva": "0x1a2b", "length": 5, "kind": "detour", "chainable": false }],
//!   "keys": ["F5"],
//!   "capabilities": ["desktop_copy", "external_input"],
//!   "sessions": ["singleplayer"],
//!   "hook_groups": ["cpu-jobs"]
//! }
//! ```
//!
//! `schema`, `id`, `engines` and `files` are required. Unknown and repeated fields refuse the whole manifest. In `requires`, `conflicts` and
//! `load.after` a name is a package id or something a package provides. `provides` entries are exclusive unless they say otherwise. A package
//! without native code, or one that hooks nothing, can say `"hooks": []`. `sessions` is `singleplayer` where it is left out; `capabilities`
//! and `hook_groups` are then empty.

use std::collections::{BTreeMap, BTreeSet};

use crate::compat::safe_name;
use crate::proxies::{self, LoadMode};

pub const MANIFEST_FILE: &str = "tequila.mod.json";
pub const SCHEMA_VERSION: u64 = 2;
/// A larger manifest is refused.
pub const MAX_MANIFEST: usize = 256 * 1024;
const MAX_DEPTH: usize = 16;
const MAX_ITEMS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Classic,
    Native,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Engine::Classic => "classic",
            Engine::Native => "native",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    NativeMod,
    VisePlugin,
    PluginHost,
    Proxy,
    Script,
    VisePackage,
    Overlay,
    Config,
    Asset,
}

impl Role {
    const ALL: [(&'static str, Role); 9] = [
        ("native-mod", Role::NativeMod),
        ("vise-plugin", Role::VisePlugin),
        ("plugin-host", Role::PluginHost),
        ("proxy", Role::Proxy),
        ("script", Role::Script),
        ("vise-package", Role::VisePackage),
        ("overlay", Role::Overlay),
        ("config", Role::Config),
        ("asset", Role::Asset),
    ];

    pub fn as_str(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, role)| *role == self)
            .map_or("", |(name, _)| name)
    }

    /// Whether a file of this role is code that runs in the process and can hook it.
    pub fn is_code(self) -> bool {
        matches!(
            self,
            Role::NativeMod | Role::VisePlugin | Role::PluginHost | Role::Proxy
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Relative to the package, with `/`.
    pub path: String,
    pub role: Role,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    pub id: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub id: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provide {
    pub name: String,
    /// No other package may provide it too.
    pub exclusive: bool,
}

/// A range of a game image that the package changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookDecl {
    /// SHA-256 of the image, 64 small hex digits.
    pub image: String,
    pub rva: u32,
    /// In bytes, never zero.
    pub length: u32,
    pub kind: String,
    /// It calls on to whatever was there, so another chainable hook may share the range.
    pub chainable: bool,
}

impl HookDecl {
    pub fn overlaps(&self, other: &HookDecl) -> bool {
        let end = |hook: &HookDecl| u64::from(hook.rva) + u64::from(hook.length);
        self.image.eq_ignore_ascii_case(&other.image)
            && u64::from(self.rva) < end(other)
            && u64::from(other.rva) < end(self)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadSpec {
    /// Loads after these, where they are there at all.
    pub after: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestV2 {
    pub id: String,
    pub name: String,
    pub version: String,
    pub engines: Vec<Engine>,
    /// SHA-256 of the supported game images, in small letters. Empty: not limited.
    pub game_images: Vec<String>,
    pub files: Vec<FileEntry>,
    pub requires: Vec<Requirement>,
    pub conflicts: Vec<Conflict>,
    pub provides: Vec<Provide>,
    pub load: LoadSpec,
    pub hooks: Vec<HookDecl>,
    /// Whether the manifest has a `hooks` field, even an empty one.
    pub hooks_declared: bool,
    /// Key names, in capitals.
    pub keys: Vec<String>,
    /// What the package asks the engine for, such as `desktop_copy`.
    pub capabilities: Vec<String>,
    /// `singleplayer` and/or `multiplayer`, never empty.
    pub sessions: Vec<String>,
    /// Named sets of hooks, such as `cpu-jobs`.
    pub hook_groups: Vec<String>,
}

/// Where a file of a package is installed, relative to the Tequila folder (the one with `tequila.exe`), never the game folder. Writing there still
/// goes through the crate's game folder check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutingDest {
    /// The Tequila folder itself: allowlisted proxies only.
    Root,
    /// A folder below it, with `/`.
    Folder(String),
    Refused(String),
}

/// Where a file of `role` goes. `id` is the package's id, except for [`Role::Proxy`], where it is the DLL's file name.
pub fn route_for_role(role: Role, id: &str, engine: Engine) -> RoutingDest {
    if !valid_id(id) {
        return RoutingDest::Refused(format!("\"{}\" is not a safe name", id.escape_debug()));
    }
    let base = match engine {
        Engine::Classic => "",
        Engine::Native => "native/",
    };
    let folder = |sub: String| RoutingDest::Folder(format!("{base}{sub}"));
    match role {
        Role::Proxy => match proxies::find(id) {
            None => RoutingDest::Refused(format!("{id} is not a known proxy DLL")),
            // Windows looks for these beside the program, which for Native is in `native\`.
            Some(proxy)
                if proxy.load_mode == LoadMode::WindowsSearch && engine == Engine::Native =>
            {
                RoutingDest::Folder("native".into())
            }
            Some(_) => RoutingDest::Root,
        },
        Role::NativeMod | Role::PluginHost => folder("mods".into()),
        Role::VisePlugin => folder("plugins".into()),
        Role::Script => folder("scripts".into()),
        Role::VisePackage => folder(format!("packages/{id}")),
        Role::Overlay => folder(format!("mods/compat/{id}")),
        Role::Config | Role::Asset => folder(format!("mods/{id}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    DuplicateId,
    MissingRequirement,
    WrongEngine,
    WrongImage,
    Conflict,
    DuplicateProvide,
    HookOverlap,
    Cycle,
    KeyCollision,
    ChainedHookOverlap,
    UndeclaredHooks,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
    /// The ids of the packages it is about.
    pub mods: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolutionReport {
    /// Ids, first loads first. Packages in or behind a cycle are left out. Only to be used when [`Self::is_ok`].
    pub load_order: Vec<String>,
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
}

impl ResolutionReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

fn issue(list: &mut Vec<Issue>, kind: IssueKind, mods: &[&str], message: String) {
    list.push(Issue {
        kind,
        mods: mods.iter().map(|id| (*id).to_owned()).collect(),
        message,
    });
}

/// Whether `manifest` goes by `name`: its id or something it provides.
fn answers_to(manifest: &ManifestV2, name: &str) -> bool {
    manifest.id.eq_ignore_ascii_case(name)
        || manifest
            .provides
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(name))
}

/// Checks the enabled packages together for one engine and, when known, one game image. The order given decides between packages that nothing else
/// orders.
pub fn resolve_graph(
    manifests: &[ManifestV2],
    engine: Engine,
    image_hash: Option<&str>,
) -> ResolutionReport {
    let image_hash = image_hash.map(str::to_ascii_lowercase);
    let mut report = ResolutionReport::default();
    let errors = &mut report.errors;
    let warnings = &mut report.warnings;
    let count = manifests.len();
    // For each package, those that load before it.
    let mut before = vec![BTreeSet::new(); count];

    for (i, m) in manifests.iter().enumerate() {
        let id = m.id.as_str();
        if manifests[..i]
            .iter()
            .any(|other| other.id.eq_ignore_ascii_case(id))
        {
            issue(
                errors,
                IssueKind::DuplicateId,
                &[id],
                format!("{id} is there twice"),
            );
        }
        if !m.engines.contains(&engine) {
            issue(
                errors,
                IssueKind::WrongEngine,
                &[id],
                format!("{id} does not support the {} engine", engine.as_str()),
            );
        }
        if let Some(hash) = &image_hash
            && !m.game_images.is_empty()
            && !m
                .game_images
                .iter()
                .any(|image| image.eq_ignore_ascii_case(hash))
        {
            issue(
                errors,
                IssueKind::WrongImage,
                &[id],
                format!("{id} does not support this game version"),
            );
        }
        for requirement in &m.requires {
            let mut found = false;
            for (j, other) in manifests.iter().enumerate() {
                if j != i && answers_to(other, &requirement.id) {
                    before[i].insert(j);
                    found = true;
                }
            }
            if !found {
                let why = requirement
                    .reason
                    .as_deref()
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default();
                issue(
                    errors,
                    IssueKind::MissingRequirement,
                    &[id],
                    format!("{id} needs {}{why}", requirement.id),
                );
            }
        }
        for name in &m.load.after {
            for (j, other) in manifests.iter().enumerate() {
                if j != i && answers_to(other, name) {
                    before[i].insert(j);
                }
            }
        }
        if !m.hooks_declared && m.files.iter().any(|file| file.role.is_code()) {
            issue(
                warnings,
                IssueKind::UndeclaredHooks,
                &[id],
                format!("{id} does not declare its hooks, so overlaps cannot be checked"),
            );
        }
    }

    let mut conflicting = BTreeSet::new();
    for (i, m) in manifests.iter().enumerate() {
        for conflict in &m.conflicts {
            for (j, other) in manifests.iter().enumerate() {
                if j != i
                    && answers_to(other, &conflict.id)
                    && conflicting.insert((i.min(j), i.max(j)))
                {
                    let why = conflict
                        .reason
                        .as_deref()
                        .map(|r| format!(" ({r})"))
                        .unwrap_or_default();
                    issue(
                        errors,
                        IssueKind::Conflict,
                        &[&m.id, &other.id],
                        format!("{} conflicts with {}{why}", m.id, other.id),
                    );
                }
            }
        }
    }

    // Who provides each name, and whether any of them wants it alone.
    let mut provided: BTreeMap<String, (Vec<&str>, bool)> = BTreeMap::new();
    let mut keys: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for m in manifests {
        for provide in &m.provides {
            let entry = provided
                .entry(provide.name.to_ascii_lowercase())
                .or_default();
            entry.0.push(&m.id);
            entry.1 |= provide.exclusive;
        }
        for key in &m.keys {
            keys.entry(key).or_default().push(&m.id);
        }
    }
    for (name, (ids, exclusive)) in &provided {
        if *exclusive && ids.len() > 1 {
            issue(
                errors,
                IssueKind::DuplicateProvide,
                ids,
                format!("{} all provide {name}", ids.join(", ")),
            );
        }
    }
    for (key, ids) in &keys {
        if ids.len() > 1 {
            issue(
                warnings,
                IssueKind::KeyCollision,
                ids,
                format!("{} all use the key {key}", ids.join(", ")),
            );
        }
    }

    let active = |hook: &&HookDecl| {
        image_hash
            .as_ref()
            .is_none_or(|hash| hook.image.eq_ignore_ascii_case(hash))
    };
    for (i, a) in manifests.iter().enumerate() {
        for b in &manifests[i + 1..] {
            // The worst overlap of the pair speaks for it.
            let mut worst: Option<(bool, u32)> = None;
            for first in a.hooks.iter().filter(active) {
                for second in b
                    .hooks
                    .iter()
                    .filter(active)
                    .filter(|second| first.overlaps(second))
                {
                    let chains = first.chainable && second.chainable;
                    if worst.is_none_or(|(chained, _)| chained && !chains) {
                        worst = Some((chains, first.rva.max(second.rva)));
                    }
                }
            }
            let ids = [a.id.as_str(), b.id.as_str()];
            match worst {
                Some((false, rva)) => {
                    issue(
                        errors,
                        IssueKind::HookOverlap,
                        &ids,
                        format!(
                            "{} and {} both change the game code at {rva:#x}",
                            a.id, b.id
                        ),
                    );
                }
                Some((true, rva)) => {
                    issue(
                        warnings,
                        IssueKind::ChainedHookOverlap,
                        &ids,
                        format!("{} and {} share a chained hook at {rva:#x}", a.id, b.id),
                    );
                }
                None => {}
            }
        }
    }

    let mut done = BTreeSet::new();
    while let Some(next) = (0..count).find(|i| !done.contains(i) && before[*i].is_subset(&done)) {
        done.insert(next);
        report.load_order.push(manifests[next].id.clone());
    }
    // Of those left over, name the ones on a cycle, not those that merely wait for one.
    let cyclic: Vec<&str> = (0..count)
        .filter(|&start| !done.contains(&start) && reaches(&before, start, start))
        .map(|i| manifests[i].id.as_str())
        .collect();
    if !cyclic.is_empty() {
        let message = format!("circular load order between {}", cyclic.join(", "));
        issue(errors, IssueKind::Cycle, &cyclic, message);
    }
    report
}

fn reaches(before: &[BTreeSet<usize>], from: usize, to: usize) -> bool {
    let mut seen = BTreeSet::new();
    let mut next: Vec<usize> = before[from].iter().copied().collect();
    while let Some(i) = next.pop() {
        if i == to {
            return true;
        }
        if seen.insert(i) {
            next.extend(&before[i]);
        }
    }
    false
}

/// Reads and checks a manifest. Anything out of order refuses all of it.
pub fn parse_manifest_json(text: &str) -> Result<ManifestV2, String> {
    if text.len() > MAX_MANIFEST {
        return Err("the manifest is too large".into());
    }
    let mut top = object(
        Json::parse(text.trim_start_matches('\u{feff}'))?,
        "the manifest",
    )?;

    // First, so that another schema is reported as such and not by its unknown fields.
    match top.remove("schema") {
        Some(Json::Number(n)) if n.parse() == Ok(SCHEMA_VERSION) => {}
        Some(_) => return Err(format!("only schema {SCHEMA_VERSION} is supported")),
        None => return Err("schema is missing".into()),
    }
    let id = identifier(top.remove("id").ok_or("id is missing")?, "id")?;
    let name = optional_string(&mut top, "name")?.unwrap_or_else(|| id.clone());
    let version = optional_string(&mut top, "version")?.unwrap_or_default();

    let mut engines = Vec::new();
    for value in array(
        top.remove("engines").ok_or("engines is missing")?,
        "engines",
    )? {
        let engine = match string(value, "engines")?.as_str() {
            "classic" => Engine::Classic,
            "native" => Engine::Native,
            other => return Err(format!("unknown engine \"{}\"", other.escape_debug())),
        };
        if !engines.contains(&engine) {
            engines.push(engine);
        }
    }
    if engines.is_empty() {
        return Err("engines is empty".into());
    }

    let mut game_images = Vec::new();
    if let Some(value) = top.remove("game") {
        let mut game = object(value, "game")?;
        if let Some(images) = game.remove("images") {
            for value in array(images, "game.images")? {
                game_images.push(image_hash(value, "game.images")?);
            }
        }
        no_more(&game, "game")?;
    }

    let mut files: Vec<FileEntry> = Vec::new();
    for value in array(top.remove("files").ok_or("files is missing")?, "files")? {
        let file = file_entry(value)?;
        if files
            .iter()
            .any(|other| other.path.eq_ignore_ascii_case(&file.path))
        {
            return Err(format!("{} is listed twice", file.path));
        }
        files.push(file);
    }
    if files.is_empty() {
        return Err("files is empty".into());
    }

    let requires: Vec<Requirement> = relations(&mut top, "requires")?
        .into_iter()
        .map(|(id, reason)| Requirement { id, reason })
        .collect();
    let conflicts: Vec<Conflict> = relations(&mut top, "conflicts")?
        .into_iter()
        .map(|(id, reason)| Conflict { id, reason })
        .collect();
    if requires
        .iter()
        .map(|r| &r.id)
        .chain(conflicts.iter().map(|c| &c.id))
        .any(|other| other.eq_ignore_ascii_case(&id))
    {
        return Err(format!("{id} requires or conflicts with itself"));
    }

    let mut provides: Vec<Provide> = Vec::new();
    for value in optional_array(&mut top, "provides")? {
        let provide = match value {
            Json::Object(mut fields) => {
                let name = identifier(
                    fields.remove("name").ok_or("provides.name is missing")?,
                    "provides.name",
                )?;
                let exclusive = fields
                    .remove("exclusive")
                    .map_or(Ok(true), |v| boolean(v, "provides.exclusive"))?;
                no_more(&fields, "provides")?;
                Provide { name, exclusive }
            }
            other => Provide {
                name: identifier(other, "provides")?,
                exclusive: true,
            },
        };
        if provides
            .iter()
            .any(|other| other.name.eq_ignore_ascii_case(&provide.name))
        {
            return Err(format!("{} is provided twice", provide.name));
        }
        provides.push(provide);
    }

    let mut load = LoadSpec::default();
    if let Some(value) = top.remove("load") {
        let mut fields = object(value, "load")?;
        for value in optional_array(&mut fields, "after")? {
            load.after.push(identifier(value, "load.after")?);
        }
        no_more(&fields, "load")?;
    }

    let hooks_declared = top.contains_key("hooks");
    let hooks = optional_array(&mut top, "hooks")?
        .into_iter()
        .map(hook)
        .collect::<Result<Vec<_>, _>>()?;

    let mut keys = Vec::new();
    for value in optional_array(&mut top, "keys")? {
        let key = string(value, "keys")?.to_ascii_uppercase();
        if key.is_empty()
            || key.len() > 32
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+_".contains(&c))
        {
            return Err(format!("invalid key \"{}\"", key.escape_debug()));
        }
        if !keys.contains(&key) {
            keys.push(key);
        }
    }

    let capabilities = identifiers(&mut top, "capabilities")?;
    let declares_sessions = top.contains_key("sessions");
    let mut sessions = identifiers(&mut top, "sessions")?;
    if let Some(other) = sessions
        .iter()
        .find(|s| !matches!(s.as_str(), "singleplayer" | "multiplayer"))
    {
        return Err(format!("unknown session \"{}\"", other.escape_debug()));
    }
    if sessions.is_empty() {
        if declares_sessions {
            return Err("sessions is empty".into());
        }
        sessions.push("singleplayer".into());
    }
    let hook_groups = identifiers(&mut top, "hook_groups")?;

    no_more(&top, "the manifest")?;
    Ok(ManifestV2 {
        id,
        name,
        version,
        engines,
        game_images,
        files,
        requires,
        conflicts,
        provides,
        load,
        hooks,
        hooks_declared,
        keys,
        capabilities,
        sessions,
        hook_groups,
    })
}

/// A safe name without spaces that Windows does not take for a device.
fn valid_id(id: &str) -> bool {
    safe_name(id) && !id.contains(' ') && !crate::windows_reserved(id)
}

fn file_entry(value: Json) -> Result<FileEntry, String> {
    let mut fields = object(value, "files")?;
    let path = string(
        fields.remove("path").ok_or("files.path is missing")?,
        "files.path",
    )?;
    let role = string(
        fields.remove("role").ok_or("files.role is missing")?,
        "files.role",
    )?;
    no_more(&fields, "files")?;
    // Splitting at `/` alone: `\`, `:` and `..` are no safe names, so none gets through.
    if path.len() > 260
        || !path
            .split('/')
            .all(|part| safe_name(part) && !crate::windows_reserved(part))
    {
        return Err(format!("unsafe file path \"{}\"", path.escape_debug()));
    }
    let role = Role::ALL
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, role)| *role)
        .ok_or_else(|| format!("unknown role \"{}\"", role.escape_debug()))?;
    let file = path.rsplit('/').next().unwrap_or_default();
    if role == Role::Proxy && !proxies::is_known_proxy(file) {
        return Err(format!("{file} is not a known proxy DLL"));
    }
    if role.is_code() && crate::mod_kind(std::path::Path::new(file)).is_none() {
        return Err(format!(
            "{file}: a {} file is a .dll or .asi",
            role.as_str()
        ));
    }
    Ok(FileEntry { path, role })
}

fn hook(value: Json) -> Result<HookDecl, String> {
    let mut fields = object(value, "hooks")?;
    let mut need = |name: &str| {
        fields
            .remove(name)
            .ok_or_else(|| format!("hooks.{name} is missing"))
    };
    let image = image_hash(need("image")?, "hooks.image")?;
    let rva = string(need("rva")?, "hooks.rva")?;
    let length = need("length")?;
    let kind = identifier(need("kind")?, "hooks.kind")?;
    let chainable = fields
        .remove("chainable")
        .map_or(Ok(false), |v| boolean(v, "hooks.chainable"))?;
    no_more(&fields, "hooks")?;
    let rva = rva
        .strip_prefix("0x")
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_hexdigit()))
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .ok_or_else(|| {
            format!(
                "hooks.rva \"{}\" is not a 32-bit 0x number",
                rva.escape_debug()
            )
        })?;
    let length = match length {
        Json::Number(n) => n.parse::<u32>().ok(),
        _ => None,
    }
    .filter(|&n| n > 0 && rva.checked_add(n).is_some())
    .ok_or("hooks.length must be a positive whole number that stays within the image")?;
    Ok(HookDecl {
        image,
        rva,
        length,
        kind,
        chainable,
    })
}

/// The entries of `requires` or `conflicts`: a name, or an object with `id` and `reason`.
fn relations(top: &mut Object, field: &str) -> Result<Vec<(String, Option<String>)>, String> {
    optional_array(top, field)?
        .into_iter()
        .map(|value| match value {
            Json::Object(mut fields) => {
                let id = identifier(
                    fields
                        .remove("id")
                        .ok_or_else(|| format!("{field}.id is missing"))?,
                    field,
                )?;
                let reason = optional_string(&mut fields, "reason")?;
                no_more(&fields, field)?;
                Ok((id, reason))
            }
            other => Ok((identifier(other, field)?, None)),
        })
        .collect()
}

type Object = BTreeMap<String, Json>;

fn object(value: Json, what: &str) -> Result<Object, String> {
    match value {
        Json::Object(fields) => Ok(fields),
        _ => Err(format!("{what} must be an object")),
    }
}

fn array(value: Json, what: &str) -> Result<Vec<Json>, String> {
    match value {
        Json::Array(items) => Ok(items),
        _ => Err(format!("{what} must be an array")),
    }
}

fn string(value: Json, what: &str) -> Result<String, String> {
    match value {
        Json::String(text) => Ok(text),
        _ => Err(format!("{what} must be a string")),
    }
}

fn boolean(value: Json, what: &str) -> Result<bool, String> {
    match value {
        Json::Bool(flag) => Ok(flag),
        _ => Err(format!("{what} must be true or false")),
    }
}

fn optional_array(fields: &mut Object, name: &str) -> Result<Vec<Json>, String> {
    fields
        .remove(name)
        .map_or(Ok(Vec::new()), |value| array(value, name))
}

fn optional_string(fields: &mut Object, name: &str) -> Result<Option<String>, String> {
    fields
        .remove(name)
        .map(|value| string(value, name))
        .transpose()
}

fn identifier(value: Json, what: &str) -> Result<String, String> {
    let text = string(value, what)?;
    if valid_id(&text) {
        Ok(text)
    } else {
        Err(format!(
            "{what}: \"{}\" is not a safe name",
            text.escape_debug()
        ))
    }
}

/// An optional list of names, each kept once.
fn identifiers(fields: &mut Object, name: &str) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for value in optional_array(fields, name)? {
        let item = identifier(value, name)?;
        if !names.contains(&item) {
            names.push(item);
        }
    }
    Ok(names)
}

fn image_hash(value: Json, what: &str) -> Result<String, String> {
    let text = string(value, what)?;
    if text.len() == 64 && text.bytes().all(|c| c.is_ascii_hexdigit()) {
        Ok(text.to_ascii_lowercase())
    } else {
        Err(format!("{what} must be a SHA-256 of 64 hex digits"))
    }
}

/// Refuses what is left after the known fields were taken.
fn no_more(fields: &Object, what: &str) -> Result<(), String> {
    match fields.keys().next() {
        Some(name) => Err(format!(
            "unknown field \"{}\" in {what}",
            name.escape_debug()
        )),
        None => Ok(()),
    }
}

enum Json {
    Null,
    Bool(bool),
    /// As written: each field says what numbers it takes.
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Object),
}

/// A strict reader (RFC 8259) that also refuses repeated names and deep nesting.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Json {
    fn parse(text: &str) -> Result<Json, String> {
        let mut reader = Reader { text, at: 0 };
        let value = reader.value(0)?;
        reader.space();
        if reader.at != text.len() {
            return Err(reader.error("there is text behind the value"));
        }
        Ok(value)
    }
}

impl Reader<'_> {
    fn error(&self, what: &str) -> String {
        format!("invalid JSON at byte {}: {what}", self.at)
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err(self.error("it is nested too deeply"));
        }
        self.space();
        match self.peek() {
            Some(b'{') => {
                self.at += 1;
                let mut fields = Object::new();
                self.list(b'}', |reader| {
                    reader.space();
                    let name = reader.string()?;
                    reader.space();
                    if !reader.eat(b':') {
                        return Err(reader.error("expected a colon"));
                    }
                    let value = reader.value(depth + 1)?;
                    if fields.insert(name, value).is_some() {
                        return Err(reader.error("a field is repeated"));
                    }
                    Ok(())
                })?;
                Ok(Json::Object(fields))
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.list(b']', |reader| {
                    items.push(reader.value(depth + 1)?);
                    Ok(())
                })?;
                Ok(Json::Array(items))
            }
            Some(b'"') => self.string().map(Json::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                for (word, value) in [
                    ("true", Json::Bool(true)),
                    ("false", Json::Bool(false)),
                    ("null", Json::Null),
                ] {
                    if self.text.as_bytes()[self.at..].starts_with(word.as_bytes()) {
                        self.at += word.len();
                        return Ok(value);
                    }
                }
                Err(self.error("expected a value"))
            }
        }
    }

    /// The comma separated items up to `close`, each read by `item`.
    fn list(
        &mut self,
        close: u8,
        mut item: impl FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        self.space();
        if self.eat(close) {
            return Ok(());
        }
        for _ in 0..MAX_ITEMS {
            item(self)?;
            self.space();
            if self.eat(close) {
                return Ok(());
            }
            if !self.eat(b',') {
                return Err(self.error("expected a comma or the end of the list"));
            }
        }
        Err(self.error("a list is too long"))
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        self.eat(b'-');
        let leading_zero = self.peek() == Some(b'0');
        let whole = self.digits();
        if whole == 0 || (leading_zero && whole > 1) {
            return Err(self.error("malformed number"));
        }
        if self.eat(b'.') && self.digits() == 0 {
            return Err(self.error("malformed number"));
        }
        if self.eat(b'e') || self.eat(b'E') {
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            if self.digits() == 0 {
                return Err(self.error("malformed number"));
            }
        }
        Ok(Json::Number(self.text[start..self.at].to_owned()))
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.eat(b'"') {
            return Err(self.error("expected a string"));
        }
        let mut out = String::new();
        loop {
            let c = self.text[self.at..]
                .chars()
                .next()
                .ok_or_else(|| self.error("a string does not end"))?;
            self.at += c.len_utf8();
            match c {
                '"' => return Ok(out),
                '\\' => out.push(self.escape()?),
                c if c < ' ' => return Err(self.error("a control character in a string")),
                c => out.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        let byte = self
            .peek()
            .ok_or_else(|| self.error("a string does not end"))?;
        self.at += 1;
        Ok(match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let mut code = self.hex4()?;
                if (0xd800..0xdc00).contains(&code) {
                    if !(self.eat(b'\\') && self.eat(b'u')) {
                        return Err(self.error("half a surrogate pair"));
                    }
                    let low = self.hex4()?;
                    if !(0xdc00..0xe000).contains(&low) {
                        return Err(self.error("half a surrogate pair"));
                    }
                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                }
                char::from_u32(code).ok_or_else(|| self.error("half a surrogate pair"))?
            }
            _ => return Err(self.error("unknown escape")),
        })
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let code = self
            .text
            .get(self.at..self.at + 4)
            .filter(|s| s.bytes().all(|c| c.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .ok_or_else(|| self.error("malformed \\u escape"))?;
        self.at += 4;
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// A valid manifest with `extra` fields, each starting with a comma.
    fn text(id: &str, extra: &str) -> String {
        format!(
            r#"{{"schema": 2, "id": "{id}", "engines": ["classic", "native"],
                "files": [{{"path": "{id}.asi", "role": "native-mod"}}]{extra}}}"#
        )
    }

    fn package(id: &str, extra: &str) -> ManifestV2 {
        parse_manifest_json(&text(id, extra)).unwrap()
    }

    /// A package with one hook.
    fn hooked(id: &str, image: &str, rva: &str, length: u32, chainable: bool) -> ManifestV2 {
        package(
            id,
            &format!(
                r#", "hooks": [{{"image": "{image}", "rva": "{rva}", "length": {length}, "kind": "detour", "chainable": {chainable}}}]"#
            ),
        )
    }

    fn kinds(issues: &[Issue]) -> Vec<IssueKind> {
        issues.iter().map(|issue| issue.kind).collect()
    }

    fn resolve(manifests: &[ManifestV2]) -> ResolutionReport {
        resolve_graph(manifests, Engine::Classic, None)
    }

    #[test]
    fn a_full_manifest_is_read() {
        let upper = IMAGE.to_ascii_uppercase();
        let m = package(
            "demo",
            &format!(
                r#", "name": "Demo \u00e9\ud83d\ude00", "version": "1.2", "game": {{"images": ["{upper}"]}},
                "requires": ["host", {{"id": "lib", "reason": "uses it"}}], "conflicts": ["old"],
                "provides": ["menu", {{"name": "api", "exclusive": false}}], "load": {{"after": ["early"]}},
                "hooks": [{{"image": "{IMAGE}", "rva": "0x1A2b", "length": 5, "kind": "detour"}}], "keys": ["f5", "F5"]"#
            ),
        );
        assert_eq!(m.name, "Demo \u{e9}\u{1f600}");
        assert_eq!(m.engines, [Engine::Classic, Engine::Native]);
        assert_eq!(m.game_images, [IMAGE]);
        assert_eq!(
            m.files,
            [FileEntry {
                path: "demo.asi".into(),
                role: Role::NativeMod
            }]
        );
        assert_eq!(
            m.requires[1],
            Requirement {
                id: "lib".into(),
                reason: Some("uses it".into())
            }
        );
        assert_eq!(m.conflicts[0].id, "old");
        assert!(m.provides[0].exclusive && !m.provides[1].exclusive);
        assert_eq!(m.load.after, ["early"]);
        assert_eq!(
            (m.hooks[0].rva, m.hooks[0].length, m.hooks[0].chainable),
            (0x1a2b, 5, false)
        );
        assert_eq!(m.keys, ["F5"]);
        assert!(m.hooks_declared && !package("demo", "").hooks_declared);
    }

    #[test]
    fn invalid_manifests_are_refused() {
        let valid = text("demo", "");
        assert!(parse_manifest_json(&format!("\u{feff}{valid}")).is_ok());
        let changed = [
            ("\"schema\": 2", "\"schema\": 1"),
            ("\"schema\": 2", "\"schema\": \"2\""),
            ("\"schema\": 2, ", ""),
            ("\"id\": \"demo\"", "\"id\": \"../demo\""),
            ("\"id\": \"demo\"", "\"id\": \"con\""),
            ("[\"classic\", \"native\"]", "[]"),
            ("\"classic\"", "\"other\""),
            ("demo.asi", "../demo.asi"),
            ("demo.asi", "sub\\\\demo.asi"),
            ("demo.asi", "C:/demo.asi"),
            ("demo.asi", "/demo.asi"),
            ("demo.asi", "com1.asi"),
            ("demo.asi", "demo.exe"),
            ("native-mod", "driver"),
            ("native-mod", "proxy"),
        ];
        for (from, to) in changed {
            let bad = valid.replace(from, to);
            assert_ne!(bad, valid, "{from}");
            assert!(parse_manifest_json(&bad).is_err(), "{bad}");
        }
        let extras = [
            r#", "unknown": 1"#,
            r#", "id": "again""#,
            r#", "game": {"images": ["abc"]}"#,
            r#", "requires": ["demo"]"#,
            r#", "keys": [""]"#,
            r#", "name": null"#,
            ",",
        ];
        for extra in extras {
            assert!(
                parse_manifest_json(&text("demo", extra)).is_err(),
                "{extra}"
            );
        }
        for broken in [
            "",
            "[1,]",
            "{",
            "{}{}",
            "{\"a\":1,\"a\":2}",
            "{\"a\": 01}",
            "{\"a\": 1.}",
            "{\"a\": \"\\x\"}",
            "{\"a\": \"\\ud800\"}",
            "{\"a\": tru}",
        ] {
            assert!(Json::parse(broken).is_err(), "{broken}");
        }
        assert!(parse_manifest_json(&"[".repeat(10_000)).is_err());
        assert!(parse_manifest_json(&" ".repeat(MAX_MANIFEST + 1)).is_err());
    }

    #[test]
    fn capabilities_sessions_and_hook_groups_are_optional() {
        let m = package("demo", "");
        assert!(m.capabilities.is_empty() && m.hook_groups.is_empty());
        assert_eq!(m.sessions, ["singleplayer"]);
        let m = package(
            "demo",
            r#", "capabilities": ["desktop_copy", "external_input", "desktop_copy"],
                "sessions": ["multiplayer", "singleplayer"], "hook_groups": ["cpu-jobs", "plugin-loader"]"#,
        );
        assert_eq!(m.capabilities, ["desktop_copy", "external_input"]);
        assert_eq!(m.sessions, ["multiplayer", "singleplayer"]);
        assert_eq!(m.hook_groups, ["cpu-jobs", "plugin-loader"]);
    }

    #[test]
    fn bad_capabilities_sessions_and_hook_groups_are_refused() {
        for extra in [
            r#", "capabilities": [""]"#,
            r#", "capabilities": ["two words"]"#,
            r#", "capabilities": ["caf\u00e9"]"#,
            r#", "capabilities": "desktop_copy""#,
            r#", "sessions": []"#,
            r#", "sessions": ["coop"]"#,
            r#", "sessions": [1]"#,
            r#", "hook_groups": ["../x"]"#,
            r#", "hook_groups": null"#,
        ] {
            assert!(
                parse_manifest_json(&text("demo", extra)).is_err(),
                "{extra}"
            );
        }
    }

    #[test]
    fn hooks_need_a_hash_a_hex_rva_and_a_length() {
        let parse = |image: &str, rva: &str, length: &str| {
            parse_manifest_json(&text(
                "demo",
                &format!(
                    r#", "hooks": [{{"image": "{image}", "rva": {rva}, "length": {length}, "kind": "detour"}}]"#
                ),
            ))
        };
        assert!(parse(IMAGE, "\"0x10\"", "1").is_ok());
        for (image, rva, length) in [
            ("abc", "\"0x10\"", "1"),
            (IMAGE, "\"10\"", "1"),
            (IMAGE, "\"0x\"", "1"),
            (IMAGE, "\"0x+1\"", "1"),
            (IMAGE, "\"0x100000000\"", "1"),
            (IMAGE, "16", "1"),
            (IMAGE, "\"0x10\"", "0"),
            (IMAGE, "\"0x10\"", "-1"),
            (IMAGE, "\"0x10\"", "1.5"),
            (IMAGE, "\"0xffffffff\"", "2"),
        ] {
            assert!(parse(image, rva, length).is_err(), "{image} {rva} {length}");
        }
    }

    #[test]
    fn requirements_and_after_order_the_load() {
        let manifests = [
            package(
                "app",
                r#", "requires": ["host-api"], "load": {"after": ["extra", "absent"]}, "hooks": []"#,
            ),
            package("host", r#", "provides": ["host-api"], "hooks": []"#),
            package("extra", r#", "hooks": []"#),
            package("free", r#", "hooks": []"#),
        ];
        let report = resolve(&manifests);
        assert!(report.is_ok() && report.warnings.is_empty(), "{report:?}");
        assert_eq!(report.load_order, ["host", "extra", "app", "free"]);
    }

    #[test]
    fn a_cycle_is_named_without_those_waiting_on_it() {
        let report = resolve(&[
            package("waits", r#", "requires": ["a"]"#),
            package("a", r#", "requires": ["b"]"#),
            package("b", r#", "load": {"after": ["a"]}"#),
            package("free", ""),
        ]);
        assert_eq!(report.load_order, ["free"]);
        assert_eq!(kinds(&report.errors), [IssueKind::Cycle]);
        assert_eq!(report.errors[0].mods, ["a", "b"]);
    }

    #[test]
    fn missing_requirement_engine_image_and_id_block() {
        let report = resolve(&[package("a", r#", "requires": ["host"]"#)]);
        assert_eq!(kinds(&report.errors), [IssueKind::MissingRequirement]);

        let mut native = package("a", "");
        native.engines = vec![Engine::Native];
        assert_eq!(
            kinds(&resolve(std::slice::from_ref(&native)).errors),
            [IssueKind::WrongEngine]
        );
        assert!(resolve_graph(&[native], Engine::Native, None).is_ok());

        let limited = [package(
            "a",
            &format!(r#", "game": {{"images": ["{IMAGE}"]}}"#),
        )];
        let wrong = resolve_graph(&limited, Engine::Classic, Some(OTHER));
        assert_eq!(kinds(&wrong.errors), [IssueKind::WrongImage]);
        assert!(
            resolve_graph(&limited, Engine::Classic, Some(&IMAGE.to_ascii_uppercase())).is_ok()
        );
        assert!(resolve(&limited).is_ok());

        let twice = resolve(&[package("a", ""), package("A", "")]);
        assert_eq!(kinds(&twice.errors), [IssueKind::DuplicateId]);
    }

    #[test]
    fn conflicts_and_exclusive_provides_block() {
        let conflict = resolve(&[
            package("a", r#", "conflicts": ["b"]"#),
            package("b", r#", "conflicts": ["a"]"#),
        ]);
        assert_eq!(kinds(&conflict.errors), [IssueKind::Conflict]);

        let exclusive = resolve(&[
            package("a", r#", "provides": ["menu"]"#),
            package("b", r#", "provides": ["Menu"]"#),
        ]);
        assert_eq!(kinds(&exclusive.errors), [IssueKind::DuplicateProvide]);

        let shared = r#", "provides": [{"name": "menu", "exclusive": false}]"#;
        assert!(resolve(&[package("a", shared), package("b", shared)]).is_ok());
    }

    #[test]
    fn overlapping_hooks_block_unless_both_chain() {
        let pair = |first: bool, second: bool| {
            [
                hooked("a", IMAGE, "0x100", 8, first),
                hooked("b", IMAGE, "0x107", 4, second),
            ]
        };
        for (first, second) in [(false, false), (true, false), (false, true)] {
            let report = resolve(&pair(first, second));
            assert_eq!(
                kinds(&report.errors),
                [IssueKind::HookOverlap],
                "{first} {second}"
            );
        }
        let chained = resolve(&pair(true, true));
        assert!(chained.is_ok());
        assert_eq!(kinds(&chained.warnings), [IssueKind::ChainedHookOverlap]);

        let apart = resolve(&[
            hooked("a", IMAGE, "0x100", 8, false),
            hooked("b", IMAGE, "0x108", 4, false),
        ]);
        assert!(apart.is_ok() && apart.warnings.is_empty());
        let images = resolve(&[
            hooked("a", IMAGE, "0x100", 8, false),
            hooked("b", OTHER, "0x100", 8, false),
        ]);
        assert!(images.is_ok());
        // Hooks for an image that is not the one running do not count.
        assert!(resolve_graph(&pair(false, false), Engine::Classic, Some(OTHER)).is_ok());
    }

    #[test]
    fn shared_keys_and_undeclared_hooks_only_warn() {
        let report = resolve(&[
            package("a", r#", "keys": ["F5"], "hooks": []"#),
            package("b", r#", "keys": ["f5"]"#),
        ]);
        assert!(report.is_ok());
        assert_eq!(
            kinds(&report.warnings),
            [IssueKind::UndeclaredHooks, IssueKind::KeyCollision]
        );
        assert_eq!(report.warnings[0].mods, ["b"]);
    }

    #[test]
    fn only_allowlisted_proxies_reach_the_root() {
        use Engine::{Classic, Native};
        for proxy in &proxies::PROXIES {
            assert_eq!(
                route_for_role(Role::Proxy, proxy.name, Classic),
                RoutingDest::Root
            );
            let native = route_for_role(Role::Proxy, proxy.name, Native);
            match proxy.load_mode {
                LoadMode::ExplicitRoot => assert_eq!(native, RoutingDest::Root),
                LoadMode::WindowsSearch => assert_eq!(native, RoutingDest::Folder("native".into())),
            }
        }
        for (_, role) in Role::ALL {
            for engine in [Classic, Native] {
                match route_for_role(role, "demo", engine) {
                    RoutingDest::Root => panic!("{role:?} reached the root"),
                    RoutingDest::Refused(_) => assert_eq!(role, Role::Proxy),
                    RoutingDest::Folder(folder) => {
                        assert!(folder.split('/').all(safe_name), "{folder}");
                        assert_eq!(folder.starts_with("native/"), engine == Native);
                    }
                }
                for bad in ["", "..", "a/b", "a\\b", "C:", "nul"] {
                    assert!(
                        matches!(route_for_role(role, bad, engine), RoutingDest::Refused(_)),
                        "{role:?} {bad}"
                    );
                }
            }
        }
        assert_eq!(
            route_for_role(Role::Overlay, "demo", Classic),
            RoutingDest::Folder("mods/compat/demo".into())
        );
        assert_eq!(
            route_for_role(Role::VisePlugin, "demo", Native),
            RoutingDest::Folder("native/plugins".into())
        );
    }
}
