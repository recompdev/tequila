use super::{
    broker::{Answer, Link},
    *,
};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};

/// A cloud that answers as Xbox's does, as far as this uses it.
#[derive(Default)]
struct Fake {
    files: BTreeMap<String, Vec<u8>>,
    blocks: BTreeMap<String, Vec<u8>>,
    /// File name to version and list.
    slots: BTreeMap<String, (u32, BTreeMap<String, String>)>,
    lock: Option<String>,
    log: Vec<String>,
    /// Answers with this instead, once the log has a line that starts so.
    fail: Option<(&'static str, u16)>,
    /// The console saves right before a line that starts so.
    race: Option<&'static str>,
    lost: Option<&'static str>,
    /// Says a slot's version in the list of all alone.
    terse: bool,
}

impl Fake {
    fn save(&mut self, slot: &str, (data, header): (Vec<u8>, Vec<u8>)) {
        let mut list = BTreeMap::new();
        for (name, bytes) in [(asav::DATA, data), (asav::HEADER, header)] {
            let id = random_uuid().unwrap();
            self.files.insert(id.clone(), bytes);
            list.insert(name.to_owned(), format!("{id},binary"));
        }
        let version = self.slots.get(slot).map_or(1, |s| s.0 + 1);
        self.slots.insert(slot.to_owned(), (version, list));
    }

    fn part(&mut self, file: &str, name: &str, bytes: &[u8]) {
        let id = random_uuid().unwrap();
        self.files.insert(id.clone(), bytes.to_vec());
        self.slots
            .get_mut(file)
            .unwrap()
            .1
            .insert(name.to_owned(), format!("{id},binary"));
    }

    fn has(&self, slot: &str) -> Vec<u8> {
        let (_, (_, list)) = self
            .slots
            .iter()
            .find(|(name, _)| name.starts_with(slot))
            .unwrap();
        self.files[list[asav::DATA].trim_end_matches(",binary")].clone()
    }
}

fn ok(body: Value) -> Result<Answer> {
    Ok(Answer {
        status: 200,
        headers: BTreeMap::new(),
        body: body.to_string().into_bytes(),
    })
}

impl Link for Fake {
    fn xuid(&self) -> &str {
        "2533274800000001"
    }

    fn gamertag(&self) -> &str {
        "Tester"
    }

    fn send(
        &mut self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: &[u8],
        _: bool,
    ) -> Result<Answer> {
        let root = format!(
            "https://titlestorage.xboxlive.com/connectedstorage/users/xuid({})/scids/{SCID}",
            self.xuid()
        );
        let path = url.strip_prefix(&root).expect("only GTA VI's storage");
        let line = format!("{method} {path}");
        self.log.push(line.clone());
        if self.race.is_some_and(|at| line.starts_with(at)) {
            self.race = None;
            self.save(ONE, asav::sample("from the console", 99, b"console"));
        }
        if self.lost.is_some_and(|at| line.starts_with(at)) {
            bail!("lost");
        }
        if let Some((at, status)) = self.fail
            && line.starts_with(at)
        {
            return Ok(Answer {
                status,
                headers: BTreeMap::new(),
                body: Vec::new(),
            });
        }
        let header = |name: &str| {
            headers
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.clone())
        };
        let body: Value = serde_json::from_slice(body).unwrap_or_default();
        if method != "GET" {
            assert!(
                self.lock.is_none() || header("x-xbl-lock-ext") == self.lock,
                "with the lock's number: {line}"
            );
        }
        if let Some(query) = path.strip_prefix('?') {
            // One slot on each page.
            let at = query
                .split_once("continuationToken=")
                .map_or(0, |(_, n)| n.parse().unwrap());
            let entry = |(name, (version, _)): (&String, &(u32, _))| json!({ "fileName": name, "displayName": "a name", "etag": version.to_string() });
            let page: Vec<_> = self.slots.iter().skip(at).take(1).map(entry).collect();
            let more = (at + 1 < self.slots.len()).then(|| (at + 1).to_string());
            return ok(json!({ "blobs": page, "pagingInfo": { "continuationToken": more } }));
        }
        match (method, path.split('?').next().unwrap()) {
            ("PUT", "/lock") => {
                self.lock = header("x-xbl-lock-ext");
                ok(json!({}))
            }
            ("DELETE", "/lock") => {
                self.lock = None;
                ok(json!({}))
            }
            ("POST", atom) if path.ends_with("?commit=true") => {
                assert!(self.lock.is_some());
                let id = atom.strip_prefix("/atoms/").unwrap();
                let data: Vec<u8> = body["blockIds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|b| self.blocks[b.as_str().unwrap()].clone())
                    .collect();
                assert_eq!(body["size"], data.len());
                self.files.insert(id.to_owned(), data);
                ok(json!({}))
            }
            ("POST", _) => {
                ok(json!({ "blobUri": "https://account1.blob.core.windows.net/x/y?sig=a%2Fb" }))
            }
            ("PUT", name) => {
                assert!(self.lock.is_some());
                let name = name.strip_prefix("/savedgames/").unwrap();
                let there = |file: &str| {
                    file.rsplit_once(',').is_some_and(|(n, kind)| {
                        n == name && kind.eq_ignore_ascii_case("savedgame")
                    })
                };
                let (_, slot) = self
                    .slots
                    .iter_mut()
                    .find(|(file, _)| there(file))
                    .expect("only slots that are there");
                if header("if-match") != Some(slot.0.to_string()) {
                    return Ok(Answer {
                        status: 412,
                        headers: BTreeMap::new(),
                        body: Vec::new(),
                    });
                }
                let list = body["atoms"].as_array().unwrap().iter();
                slot.1 = list
                    .map(|a| {
                        (
                            a["name"].as_str().unwrap().into(),
                            format!("{},binary", a["atom"].as_str().unwrap()),
                        )
                    })
                    .collect();
                slot.0 += 1;
                ok(json!({}))
            }
            ("GET", name) if self.slots.contains_key(&name[1..]) => {
                let (version, list) = &self.slots[&name[1..]];
                let mut answer = ok(json!({ "atoms": list }))?;
                if !self.terse {
                    answer.headers.insert("etag".into(), version.to_string());
                }
                Ok(answer)
            }
            ("GET", id) => Ok(Answer {
                status: 200,
                headers: BTreeMap::new(),
                body: self.files[id[1..].trim_end_matches(",binary")].clone(),
            }),
            _ => panic!("{line}"),
        }
    }

    fn upload(&mut self, url: &str, block: &[u8]) -> Result<Answer> {
        let rest = url
            .strip_prefix(
                "https://account1.blob.core.windows.net/x/y?sig=a%2Fb&comp=block&blockid=",
            )
            .expect("the address as it was given");
        let id = rest
            .replace("%3D", "=")
            .replace("%2B", "+")
            .replace("%2F", "/");
        assert_eq!(BASE64.decode(&id).unwrap().len(), 4);
        self.blocks.insert(id, block.to_vec());
        Ok(Answer {
            status: 201,
            headers: BTreeMap::new(),
            body: Vec::new(),
        })
    }
}

struct Pc(tempfile::TempDir);

impl Pc {
    fn new() -> Pc {
        Pc(tempfile::tempdir().unwrap())
    }

    fn data(&self) -> &Path {
        self.0.path()
    }

    fn save(&self, slot: &str, (data, header): (Vec<u8>, Vec<u8>)) {
        let parts = Parts::from([
            (asav::DATA.to_owned(), data),
            (asav::HEADER.to_owned(), header),
        ]);
        put(&crate::saves::live(self.data()), slot, &parts).unwrap();
    }

    fn has(&self, slot: &str) -> Vec<u8> {
        local(&crate::saves::live(self.data()), slot)
            .unwrap()
            .unwrap()[asav::DATA]
            .clone()
    }

    fn check(&self, fake: &mut Fake) -> Overview {
        let xbox = download(fake, &work(self.data()).unwrap()).unwrap();
        compare(self.data(), fake.gamertag().into(), account(fake), xbox).unwrap()
    }

    fn states(&self, fake: &mut Fake) -> Vec<(String, State)> {
        self.check(fake)
            .slots
            .into_iter()
            .map(|s| (s.slot, s.state))
            .collect()
    }

    fn sync(&self, fake: &mut Fake, wanted: &[(&str, To)]) -> Result<String> {
        let shown = self.check(fake);
        let choices: Vec<_> = wanted
            .iter()
            .map(|&(slot, to)| choice(&shown, slot, to))
            .collect();
        sync(fake, self.data(), &shown.account, &choices)
    }
}

fn choice(shown: &Overview, slot: &str, to: To) -> Choice {
    let s = shown.slots.iter().find(|s| s.slot == slot).unwrap();
    Choice {
        slot: slot.into(),
        to,
        xbox: s.xbox.as_ref().unwrap().hash.clone(),
        pc: s.pc.as_ref().map(|p| p.hash.clone()),
    }
}

/// (Xbox lists the kind in small letters.)
const ONE: &str = "SARC0001,savedgame";

#[test]
fn a_save_goes_there_and_back_and_only_what_is_new_does() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    fake.save(ONE, asav::sample("Slam Dunk", 10, b"one"));
    fake.save(
        "SARC0015,savedgame",
        asav::sample("(Autosave)", 11, &vec![5; BIG]),
    );
    // (Neither the settings nor the profile are a story's.)
    fake.save("Player,savedgame", (b"p".to_vec(), b"p".to_vec()));
    pc.save("SARC0004", asav::sample("mine", 12, b"four"));
    let shown = pc.check(&mut fake);
    assert_eq!(shown.slots[0].xbox.as_ref().unwrap().title, "Slam Dunk");
    assert_eq!(
        pc.states(&mut fake),
        [
            ("SARC0001".into(), State::OnlyXbox),
            ("SARC0004".into(), State::OnlyPc),
            ("SARC0015".into(), State::OnlyXbox)
        ]
    );
    assert!(
        fake.log.iter().all(|line| line.starts_with("GET ")),
        "a look changes nothing"
    );

    pc.sync(&mut fake, &[("SARC0001", To::Pc), ("SARC0015", To::Pc)])
        .unwrap();
    assert_eq!(
        (pc.has("SARC0001"), pc.has("SARC0015")),
        (fake.has("SARC0001"), fake.has("SARC0015"))
    );
    assert_eq!(
        pc.has("SARC0004"),
        asav::sample("mine", 12, b"four").0,
        "the others stay"
    );
    assert_eq!(crate::saves::list_save_backups(pc.data()).unwrap().len(), 1);
    assert_eq!(pc.states(&mut fake)[0].1, State::Same);

    pc.save("SARC0001", asav::sample("Slam Dunk", 20, &vec![9; BIG]));
    assert_eq!(pc.states(&mut fake)[0].1, State::PcNewer);
    pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap();
    assert_eq!(fake.has("SARC0001"), pc.has("SARC0001"));
    assert!(fake.lock.is_none());
    assert_eq!(pc.states(&mut fake)[0].1, State::Same);

    fake.save(ONE, asav::sample("Slam Dunk", 30, b"three"));
    assert_eq!(pc.states(&mut fake)[0].1, State::XboxNewer);
    pc.save("SARC0001", asav::sample("Slam Dunk", 31, b"other"));
    assert_eq!(pc.states(&mut fake)[0].1, State::Both);
}

#[test]
fn slots_are_known_in_whatever_letters_xbox_writes_them() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    for (n, name) in ["SARC0001,savedGame", "sarc0002,savedgame", "SARC0003"]
        .into_iter()
        .enumerate()
    {
        fake.save(name, asav::sample("there", 10 + n as u64, b"there"));
    }
    for name in ["SARC00004,savedgame", "SARC0005,binary", "Player,savedgame"] {
        fake.save(name, asav::sample("no slot", 20, b"no slot"));
    }
    assert_eq!(
        pc.states(&mut fake),
        ["SARC0001", "SARC0002", "SARC0003"].map(|slot| (slot.to_owned(), State::OnlyXbox))
    );
    assert_eq!(
        pc.check(&mut fake).others,
        ["Player,savedgame", "SARC00004,savedgame", "SARC0005,binary"]
    );
    for slot in ["SARC0001", "SARC0002"] {
        pc.save(slot, asav::sample("here", 30, b"here"));
        pc.sync(&mut fake, &[(slot, To::Xbox)]).unwrap();
    }
    assert_eq!(
        (fake.has("SARC0001"), fake.has("sarc0002")),
        (pc.has("SARC0001"), pc.has("SARC0002"))
    );
    // (How to change one that is named so, nobody has seen.)
    pc.save("SARC0003", asav::sample("here", 30, b"here"));
    assert!(pc.sync(&mut fake, &[("SARC0003", To::Xbox)]).is_err());
    assert_eq!(fake.has("SARC0003"), asav::sample("there", 12, b"there").0);
}

#[test]
fn an_account_without_saves_is_no_error() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    pc.save("SARC0001", asav::sample("mine", 12, b"mine"));
    fake.fail = Some(("GET ?", 404));
    assert_eq!(pc.states(&mut fake), [("SARC0001".into(), State::OnlyPc)]);
    fake.fail = Some(("GET ?", 403));
    assert!(download(&mut fake, &work(pc.data()).unwrap()).is_err());
}

#[test]
fn the_version_of_a_slot_may_be_in_the_list_of_all_alone() {
    let (pc, mut fake) = (
        Pc::new(),
        Fake {
            terse: true,
            ..Fake::default()
        },
    );
    fake.save(ONE, asav::sample("old", 10, b"old"));
    pc.save("SARC0001", asav::sample("new", 20, b"new"));
    pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap();
    assert_eq!(fake.has("SARC0001"), pc.has("SARC0001"));
    pc.save("SARC0001", asav::sample("newer", 21, b"newer"));
    for at in ["POST /atoms/", "PUT /savedgames/"] {
        fake.race = Some(at);
        assert!(
            pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).is_err(),
            "{at}"
        );
        assert_eq!(
            fake.has("SARC0001"),
            asav::sample("from the console", 99, b"console").0
        );
    }
}

#[test]
fn a_part_that_is_no_story_goes_along_and_stays_on_xbox() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    fake.save(ONE, asav::sample("old", 10, b"old"));
    fake.part(ONE, "Thumbnail", b"picture");
    pc.sync(&mut fake, &[("SARC0001", To::Pc)]).unwrap();
    let here = local(&crate::saves::live(pc.data()), "SARC0001")
        .unwrap()
        .unwrap();
    assert_eq!(
        (here.len(), here["Thumbnail"].as_slice()),
        (3, b"picture".as_slice())
    );

    // The game here writes the story alone.
    pc.save("SARC0001", asav::sample("new", 20, b"new"));
    pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap();
    assert_eq!(fake.has("SARC0001"), pc.has("SARC0001"));
    assert_eq!(
        fake.slots[ONE].1.keys().collect::<Vec<_>>(),
        [asav::DATA, asav::HEADER, "Thumbnail"]
    );
    let shown = pc.check(&mut fake);
    undo(&mut fake, pc.data(), &shown.account).unwrap();
    assert_eq!(fake.has("SARC0001"), asav::sample("old", 10, b"old").0);
    assert_eq!(fake.slots[ONE].1.len(), 3);
}

/// More than one block.
const BIG: usize = (4 << 20) + 10;

#[test]
fn what_xbox_had_is_copied_and_can_be_put_back() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    fake.save(ONE, asav::sample("old", 10, b"old"));
    let old = fake.has("SARC0001");
    pc.save("SARC0001", asav::sample("new", 20, b"new"));
    assert!(pc.check(&mut fake).sent.is_none());
    pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap();
    let shown = pc.check(&mut fake);
    assert!(shown.sent.is_some());
    undo(&mut fake, pc.data(), &shown.account).unwrap();
    assert_eq!(fake.has("SARC0001"), old);
    assert_ne!(pc.has("SARC0001"), old, "this PC's stays");
    assert_eq!(pc.states(&mut fake)[0].1, State::XboxNewer);
    // And that can be taken back as well.
    undo(&mut fake, pc.data(), &shown.account).unwrap();
    assert_eq!(fake.has("SARC0001"), pc.has("SARC0001"));
}

#[test]
fn a_save_that_changed_since_the_look_is_not_replaced() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    fake.save(ONE, asav::sample("old", 10, b"old"));
    pc.save("SARC0001", asav::sample("new", 20, b"new"));
    let shown = pc.check(&mut fake);
    fake.save(ONE, asav::sample("played on", 30, b"on"));
    for to in [To::Pc, To::Xbox] {
        assert!(
            sync(
                &mut fake,
                pc.data(),
                &shown.account,
                &[choice(&shown, "SARC0001", to)]
            )
            .is_err()
        );
    }
    assert!(
        sync(
            &mut fake,
            pc.data(),
            "another",
            &[choice(&shown, "SARC0001", To::Pc)]
        )
        .is_err()
    );
    assert_eq!(fake.has("SARC0001"), asav::sample("played on", 30, b"on").0);

    // While it is being sent, before the list is swapped and at that very moment.
    for at in ["POST /atoms/", "PUT /savedgames/"] {
        fake.race = Some(at);
        assert!(
            pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).is_err(),
            "{at}"
        );
        assert_eq!(
            fake.has("SARC0001"),
            asav::sample("from the console", 99, b"console").0
        );
        assert!(fake.lock.is_none());
        assert!(
            pc.check(&mut fake).sent.is_none(),
            "nothing was sent, so nothing is put back over the console's"
        );
    }
    assert_eq!(pc.has("SARC0001"), asav::sample("new", 20, b"new").0);
}

#[test]
fn a_failure_leaves_both_sides_and_no_lock() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    fake.save(ONE, asav::sample("old", 10, b"old"));
    pc.save("SARC0001", asav::sample("new", 20, b"new"));
    for at in ["POST /atoms/", "PUT /savedgames/", "PUT /lock"] {
        fake.fail = Some((at, 500));
        assert!(
            pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).is_err(),
            "{at}"
        );
        assert_eq!(fake.has("SARC0001"), asav::sample("old", 10, b"old").0);
        assert!(fake.lock.is_none(), "{at}");
    }
    fake.fail = Some(("PUT /lock", 409));
    let error = pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap_err();
    assert!(error.to_string().contains("Close GTA VI"), "{error}");
    fake.fail = None;

    // The lock's way back is lost: the next time gives it back first.
    fake.lost = Some("DELETE /lock");
    pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap();
    assert!(fake.lock.is_some());
    fake.lost = None;
    pc.save("SARC0001", asav::sample("newer", 21, b"newer"));
    pc.sync(&mut fake, &[("SARC0001", To::Xbox)]).unwrap();
    assert!(fake.lock.is_none());
}

#[test]
fn a_damaged_save_goes_nowhere() {
    let (pc, mut fake) = (Pc::new(), Fake::default());
    let (mut data, header) = asav::sample("old", 10, b"old");
    data[0x30] ^= 1;
    fake.save(ONE, (data, header));
    pc.save("SARC0001", asav::sample("new", 20, b"new"));
    assert_eq!(pc.states(&mut fake)[0].1, State::Unreadable);
    assert!(pc.sync(&mut fake, &[("SARC0001", To::Pc)]).is_err());
    assert_eq!(pc.has("SARC0001"), asav::sample("new", 20, b"new").0);
}

#[test]
fn times_are_written_as_xbox_and_the_copies_have_them() {
    assert_eq!(
        iso(Duration::new(1_798_650_113, 123_456_789)),
        "2026-12-30T17:01:53.123456+00:00"
    );
    assert_eq!(folder_time(1_798_650_113_007), "20261230-170153-007");
}

#[test]
fn random_names_have_their_length() {
    assert!(random_uuid().unwrap().len() == 36 && random_hex(16).unwrap().len() == 32);
}

/// The way from Xbox to here with the account of the Xbox app, into a folder of its own: nothing is
/// sent, and the player's saves stay as they are. `cargo test the_real_cloud -- --ignored
/// --nocapture`
#[test]
#[ignore = "needs Windows, and the Xbox app signed in"]
fn the_real_cloud_is_read_whole() {
    let pc = Pc::new();
    let found = look(pc.data()).unwrap();
    println!(
        "{} has {} slots, and {:?}",
        found.gamertag,
        found.xbox.slots.len(),
        found.xbox.others
    );
    for container in found.xbox.slots.values() {
        println!("{container}");
    }
    let shown = found.compare(pc.data()).unwrap();
    for slot in &shown.slots {
        println!("{slot:?}");
    }
    let wanted: Vec<_> = shown
        .slots
        .iter()
        .filter(|s| s.state == State::OnlyXbox)
        .map(|s| choice(&shown, &s.slot, To::Pc))
        .collect();
    if !wanted.is_empty() {
        println!("{}", copy(pc.data(), &shown.account, &wanted).unwrap());
        let again = look(pc.data()).unwrap().compare(pc.data()).unwrap();
        assert!(
            again
                .slots
                .iter()
                .all(|s| [State::Same, State::Unreadable].contains(&s.state)),
            "{again:?}"
        );
    }
}
