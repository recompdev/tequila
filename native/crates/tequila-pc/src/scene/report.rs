//! What a benchmark scene (`benchmark NAME`) came to: `summary.json` in the shots folder, written anew at every stop, so
//! a run that dies or stalls leaves `"outcome": "incomplete"` and never looks like one that went well. A stop is a
//! `go` and the steps up to the next; a failed one is recorded and the scene goes on with the next.
//!
//! The contract (what was run, what was measured, a run without frames has failed, an unfinished run says so) follows

use std::path::PathBuf;

use serde_json::{Value, json};

/// The frames of one `measure`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Measured {
    pub(super) name: String,
    /// How long each took, in milliseconds. Never empty.
    pub(super) times: Vec<f32>,
    /// Another program's window was in front at some time of it.
    pub(super) unfocused: bool,
}

impl Measured {
    fn json(&self) -> Value {
        let mut sorted = self.times.clone();
        sorted.sort_unstable_by(f32::total_cmp);
        let n = sorted.len();
        let long: f32 = sorted.iter().sum();
        json!({
            "name": self.name,
            "frames": n,
            "duration_ms": long,
            "fps": 1000.0 * n as f32 / long.max(1.0),
            "p99_ms": sorted[(n * 99).div_ceil(100).saturating_sub(1)],
            "worst_ms": sorted[n - 1],
            "unfocused": self.unfocused,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct Stop {
    name: String,
    /// `not_run`, `running`, `passed`, `failed` or `cancelled`.
    status: &'static str,
    error: Option<String>,
    conditions: Conditions,
    shots: Vec<String>,
    measures: Vec<Measured>,
    /// The player had the controls: its pictures may show their view.
    player_took_over: bool,
}

/// What the scene last asked of the world.
#[derive(Debug, Clone, Default)]
pub(super) struct Conditions {
    pub(super) clock: Option<(u32, u32)>,
    pub(super) weather: Option<String>,
    pub(super) wanted: u32,
    pub(super) invincible: bool,
}

#[derive(Debug)]
pub(super) struct Report {
    name: String,
    file: PathBuf,
    /// The scene's own text and the lines of `settings.ini`, for running it the same way again.
    pub(super) scene: String,
    pub(super) settings: Vec<String>,
    stops: Vec<Stop>,
    /// The stop under way.
    current: Option<usize>,
    /// How many `go`s have begun.
    begun: usize,
    pub(super) conditions: Conditions,
    /// `completed`, `failed`, `cancelled`, or while it runs `incomplete`.
    outcome: &'static str,
    error: Option<String>,
}

impl Report {
    pub(super) fn new(name: String, stops: impl Iterator<Item = String>, file: PathBuf) -> Report {
        let stops = stops.map(|name| Stop { name, status: "not_run", ..Stop::default() }).collect();
        Report { name, file, scene: String::new(), settings: Vec::new(), stops, current: None, begun: 0, conditions: Conditions::default(), outcome: "incomplete", error: None }
    }

    fn stop(&mut self) -> Option<&mut Stop> {
        self.stops.get_mut(self.current?)
    }

    /// The stop under way is over, and went well unless it has failed.
    fn close(&mut self) {
        let conditions = self.conditions.clone();
        if let Some(stop) = self.stop().filter(|stop| stop.status == "running") {
            stop.status = "passed";
            stop.conditions = conditions;
        }
        self.current = None;
    }

    /// The next `go` begins.
    pub(super) fn begins(&mut self) {
        self.close();
        self.current = Some(self.begun);
        self.begun += 1;
        if let Some(stop) = self.stop() {
            stop.status = "running";
        }
        self.write();
    }

    /// The stop under way has failed; false: there is none, so it is the whole run that has.
    pub(super) fn fails(&mut self, why: &str) -> bool {
        let conditions = self.conditions.clone();
        let Some(stop) = self.stop() else { return false };
        stop.status = "failed";
        stop.error = Some(why.to_owned());
        stop.conditions = conditions;
        self.current = None;
        self.write();
        true
    }

    pub(super) fn shot(&mut self, file: String) {
        if let Some(stop) = self.stop() {
            stop.shots.push(file);
        }
    }

    pub(super) fn measured(&mut self, measured: Measured) {
        if let Some(stop) = self.stop() {
            stop.measures.push(measured);
        }
    }

    pub(super) fn taken_over(&mut self) {
        if let Some(stop) = self.stop() {
            stop.player_took_over = true;
        }
    }

    /// The scene has ended, `lost` if it could not go on.
    pub(super) fn ends(&mut self, lost: Option<&str>) {
        match lost {
            Some(why) => {
                self.fails(why);
                self.error = Some(why.to_owned());
            }
            None => self.close(),
        }
        let passed = self.stops.iter().all(|stop| stop.status == "passed");
        self.outcome = if lost.is_none() && passed { "completed" } else { "failed" };
        self.write();
    }

    /// The player ended the run: the stop under way is cancelled with it.
    pub(super) fn cancels(&mut self) {
        let conditions = self.conditions.clone();
        if let Some(stop) = self.stop() {
            stop.status = "cancelled";
            stop.conditions = conditions;
        }
        self.current = None;
        self.outcome = "cancelled";
        self.write();
    }

    pub(super) fn json(&self) -> Value {
        let stops: Vec<Value> = self
            .stops
            .iter()
            .map(|stop| {
                let c = &stop.conditions;
                json!({
                    "name": stop.name,
                    "status": stop.status,
                    "error": stop.error,
                    "clock": c.clock.map(|(h, m)| format!("{h:02}:{m:02}")),
                    "weather": c.weather,
                    "wanted": c.wanted,
                    "invincible": c.invincible,
                    "shots": stop.shots,
                    "measures": stop.measures.iter().map(Measured::json).collect::<Vec<_>>(),
                    "player_took_over": stop.player_took_over,
                })
            })
            .collect();
        json!({
            "schema_version": 1,
            "benchmark": self.name,
            "tequila_version": env!("CARGO_PKG_VERSION"),
            "outcome": self.outcome,
            "error": self.error,
            "stops": stops,
            "settings_ini": self.settings,
            "scene": self.scene,
        })
    }

    /// The whole file at once: a half-written one is never read.
    pub(super) fn write(&self) {
        let part = self.file.with_extension("json.part");
        let written = serde_json::to_vec_pretty(&self.json())
            .map_err(std::io::Error::from)
            .and_then(|text| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, &self.file));
        if let Err(why) = written {
            tracing::warn!("scene: {}: {why}", self.file.display());
        }
    }
}
