//! Generated pictures by Apex Neural Rendering (ANR), one to five between the engine's frames, on cards of every maker. Experimental.
//!
//! What a frame is made of comes from [`super::generate`], as for the other generators, and [`super::anr`] gets the library. A feature takes it from a
//! moment to half a minute to make (the first time on a PC), so a thread of its own does that: until it is there the frames are shown as they are.
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use tequila_anr::{Between, Feature};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use super::dlss::held;
use super::dlssg::Work;
use super::generate::single;

/// What a feature is made for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct For {
    pub(super) size: [u32; 2],
    pub(super) format: DXGI_FORMAT,
    /// The picture is made for a screen in HDR.
    pub(super) bright: bool,
}

/// For one thread at a time, whoever has the screen. It goes when the last list that used it has run: whoever records with it keeps it until then.
pub(super) struct Context {
    feature: Feature,
    next: u64,
    pub(super) of: For,
}

enum Making {
    Coming(Receiver<Result<Context, String>>),
    There(Context),
}

static MAKING: Mutex<Option<Making>> = Mutex::new(None);

/// Whether one is on its way, for the menu.
pub(super) fn comes() -> bool {
    matches!(*held(&MAKING), Some(Making::Coming(_)))
}

fn make(of: For) -> Result<Context, String> {
    let library = super::anr::library().ok_or("ANR is not there")?;
    let began = Instant::now();
    let feature = library.frames(of.size, of.format.0 as u32, of.bright)?;
    let info = feature.info().map_or_else(String::new, |i| format!(": {}, {}, {}, {} MiB", i.model, i.path, i.precision, i.bytes >> 20));
    tracing::info!("ANR: frame generation made for {of:?} in {:?}{info}", began.elapsed());
    Ok(Context { feature, next: 0, of })
}

/// Whether one for this is there to be taken; if not, it is on its way from here on. An error: it is not made, and why.
pub(super) fn ready(of: For) -> Result<bool, String> {
    let mut making = held(&MAKING);
    if let Some(Making::Coming(rx)) = &*making {
        match rx.try_recv() {
            // (For whatever it was: one at a time is made.)
            Ok(Ok(context)) => *making = Some(Making::There(context)),
            Ok(Err(why)) => {
                *making = None;
                return Err(why);
            }
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => {
                *making = None;
                return Err("the thread that makes it is gone".into());
            }
        }
    }
    if matches!(&*making, Some(Making::There(context)) if context.of == of) {
        return Ok(true);
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let work = move || _ = tx.send(make(of));
    std::thread::Builder::new().name("ANR makes frames".into()).spawn(work).map_err(|e| format!("no thread for it: {e}"))?;
    // (One that was for something else goes here: no list has used it.)
    *making = Some(Making::Coming(rx));
    Ok(false)
}

fn size_of_texture(texture: &ID3D12Resource) -> [u32; 2] {
    // SAFETY: a plain query.
    let desc = unsafe { texture.GetDesc() };
    [u32::try_from(desc.Width).unwrap_or(u32::MAX), desc.Height]
}

/// Why a frame is not given to a feature: the library would read or write beside a texture. Each of the engine's by the part that is used, and how
/// large it is.
fn does_not_fit(size: [u32; 2], engines: [([u32; 2], [u32; 2]); 2], ours: impl IntoIterator<Item = [u32; 2]>) -> Option<String> {
    let inside = |(part, of): ([u32; 2], [u32; 2])| !part.contains(&0) && part[0] <= of[0] && part[1] <= of[1];
    let fits = engines.into_iter().all(inside) && ours.into_iter().all(|of| of == size);
    (!fits).then(|| format!("depth and movements (used, there) {engines:?} or the pictures do not fit {size:?}"))
}

impl Context {
    /// The one [`ready`] has.
    pub(super) fn take(of: For) -> Result<Context, String> {
        let mut making = held(&MAKING);
        match making.take() {
            Some(Making::There(context)) if context.of == of => Ok(context),
            other => {
                *making = other;
                Err("it is not made yet".into())
            }
        }
    }

    /// Records all pictures between the last frame's and this one's.
    ///
    /// # Safety
    /// As [`super::dlssg::Feature::record`].
    pub(super) unsafe fn record(&mut self, list: &ID3D12GraphicsCommandList7, work: &Work) -> Result<(), String> {
        let (said, copies) = (&work.inputs.said, &work.inputs.copies);
        let engines = [(said.render, size_of_texture(&copies.depth)), (said.vectors_size, size_of_texture(&copies.vectors))];
        if let Some(why) = does_not_fit(self.of.size, engines, std::iter::once(work.picture).chain(work.into).map(size_of_texture)) {
            return Err(why);
        }
        let frame = self.next;
        self.next += 1;
        let [right, up, forward, _] = work.view.axes();
        let (to_before, from_before) = (single(&work.view.to(work.earlier)), single(&work.earlier.to(work.view)));
        for (index, into) in (1..).zip(work.into) {
            let one = Between {
                picture: work.picture.as_raw(),
                depth: copies.depth.as_raw(),
                vectors: copies.vectors.as_raw(),
                into: into.as_raw(),
                depth_size: said.render,
                vectors_size: said.vectors_size,
                count: work.into.len() as u32,
                index,
                frame,
                vectors_scale: said.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
                jitter: said.jitter,
                planes: said.planes,
                bright: work.bright,
                inverted: said.inverted,
                jittered: said.vectors_jittered,
                reset: work.reset,
                to_before,
                from_before,
                axes: [right, up, forward],
            };
            // SAFETY: the caller's: an open list, and textures that stay with it and lie as they are said to.
            unsafe { self.feature.between(list.as_raw(), &one) }?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "anrfg_tests.rs"]
mod tests;
