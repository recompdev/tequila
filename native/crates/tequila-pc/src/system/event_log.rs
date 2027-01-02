//! What Windows' `System` log says of the display driver just now, for the log of a crash or a lost device.
//!
//! `wevtapi.dll` is loaded when first asked: where it, or one of its functions, is missing or fails, there is nothing to report.
//! Asking talks to the event log's service, so not while the loader's lock is held.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

/// Who writes of the display driver there.
const PROVIDERS: [&str; 4] = ["nvlddmkm", "amdwddmg", "amdkmdag", "Display"];
/// How far back [`recent_display_resets`] looks, in milliseconds.
const RECENT_MS: u64 = 15_000;

const BATCH: usize = 16;
const MOST_EVENTS: usize = 32;
/// The most bytes of XML an event is read with; a larger one is left out.
const MOST_XML: u32 = 64 * 1024;
/// The most bytes of a line.
const MOST_LINE: usize = 512;
/// How long one batch is waited for, and all of them.
const NEXT_MS: u32 = 250;
const PATIENCE: Duration = Duration::from_secs(1);

// From `winevt.h`.
const QUERY_CHANNEL_PATH: u32 = 0x1;
const QUERY_REVERSE_DIRECTION: u32 = 0x200;
const RENDER_EVENT_XML: u32 = 1;

/// An `EVT_HANDLE`.
type Handle = isize;
type Query = unsafe extern "system" fn(Handle, *const u16, *const u16, u32) -> Handle;
type Next = unsafe extern "system" fn(Handle, u32, *mut Handle, u32, u32, *mut u32) -> i32;
type Render =
    unsafe extern "system" fn(Handle, Handle, u32, u32, *mut c_void, *mut u32, *mut u32) -> i32;
type Close = unsafe extern "system" fn(Handle) -> i32;

#[derive(Clone, Copy)]
struct Api {
    query: Query,
    next: Next,
    render: Render,
    close: Close,
}

/// The functions of `wevtapi.dll`, which stays loaded.
fn api() -> Option<Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    *API.get_or_init(|| {
        let name = wide("wevtapi.dll");
        // SAFETY: a text with its end; only the system's own folder is searched.
        let library =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if library.is_null() {
            return None;
        }
        // SAFETY: a loaded library and a name with its end.
        let find = |name: &[u8]| unsafe { GetProcAddress(library, name.as_ptr()) };
        // SAFETY: each function has the signature `winevt.h` gives it.
        unsafe {
            Some(Api {
                query: std::mem::transmute::<_, Query>(find(b"EvtQuery\0")?),
                next: std::mem::transmute::<_, Next>(find(b"EvtNext\0")?),
                render: std::mem::transmute::<_, Render>(find(b"EvtRender\0")?),
                close: std::mem::transmute::<_, Close>(find(b"EvtClose\0")?),
            })
        }
    })
}

/// A handle of the event log's, closed when dropped.
struct Owned {
    handle: Handle,
    close: Close,
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: a handle we were given and close once.
        unsafe { (self.close)(self.handle) };
    }
}

/// The display driver's events of the last 15 seconds, newest first.
pub(crate) fn recent_display_resets() -> Vec<String> {
    recent_gpu_events(RECENT_MS)
}

/// The display driver's events of the last `window_ms` milliseconds, newest first, a line each.
pub(crate) fn recent_gpu_events(window_ms: u64) -> Vec<String> {
    let mut lines = Vec::new();
    let Some(api) = api() else { return lines };
    let (channel, query) = (wide("System"), wide(&xpath(window_ms)));
    let flags = QUERY_CHANNEL_PATH | QUERY_REVERSE_DIRECTION;
    // SAFETY: this machine's log, and texts with their ends.
    let found = unsafe { (api.query)(0, channel.as_ptr(), query.as_ptr(), flags) };
    if found == 0 {
        return lines;
    }
    let found = Owned {
        handle: found,
        close: api.close,
    };
    let started = Instant::now();
    while lines.len() < MOST_EVENTS && started.elapsed() < PATIENCE {
        let mut handles: [Handle; BATCH] = [0; BATCH];
        let mut returned = 0;
        // SAFETY: room for as many handles as asked for.
        let more = unsafe {
            (api.next)(
                found.handle,
                BATCH as u32,
                handles.as_mut_ptr(),
                NEXT_MS,
                0,
                &mut returned,
            )
        };
        // `ERROR_NO_MORE_ITEMS` at the end; after any other failure there is no more to have either.
        if more == 0 || returned == 0 {
            break;
        }
        // All of the batch is owned before any is read, so that none stays open.
        let events: Vec<Owned> = handles
            .iter()
            .take(returned as usize)
            .map(|&handle| Owned {
                handle,
                close: api.close,
            })
            .collect();
        let room = MOST_EVENTS - lines.len();
        lines.extend(
            events
                .iter()
                .filter_map(|event| render(api, event.handle))
                .map(|x| summary(&x))
                .take(room),
        );
    }
    lines
}

/// An event as XML: first how large it is, then the text itself.
fn render(api: Api, event: Handle) -> Option<String> {
    let (mut used, mut values) = (0, 0);
    // SAFETY: no room, so only the size is written.
    let sized = unsafe {
        (api.render)(
            0,
            event,
            RENDER_EVENT_XML,
            0,
            null_mut(),
            &mut used,
            &mut values,
        )
    };
    // SAFETY: reads this thread's last error.
    if sized != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    if used == 0 || used > MOST_XML {
        return None;
    }
    let mut buffer = vec![0u16; (used as usize).div_ceil(2)];
    let size = (buffer.len() * 2) as u32;
    let room = buffer.as_mut_ptr().cast();
    // SAFETY: `size` bytes of room.
    let read = unsafe {
        (api.render)(
            0,
            event,
            RENDER_EVENT_XML,
            size,
            room,
            &mut used,
            &mut values,
        )
    };
    if read == 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What is asked of the log. Nothing in it comes from outside but a number.
fn xpath(window_ms: u64) -> String {
    let names = PROVIDERS.map(|name| format!("@Name='{name}'")).join(" or ");
    format!("*[System[Provider[{names}] and TimeCreated[timediff(@SystemTime) <= {window_ms}]]]")
}

/// An event's XML as a line: when, who, which, how grave, and what it says. The computer and the user are left out.
fn summary(xml: &str) -> String {
    let field = |tag: &str, name: &str| {
        element(xml, tag).and_then(|(attributes, _, _)| attribute(attributes, name))
    };
    let body = |tag: &str| element(xml, tag).map(|(_, body, _)| body);
    let mut line = format!(
        "{} {} id={} level={}",
        field("TimeCreated", "SystemTime").unwrap_or("?"),
        field("Provider", "Name").unwrap_or("?"),
        body("EventID").unwrap_or("?"),
        body("Level").unwrap_or("?"),
    );
    let mut rest = body("EventData").unwrap_or("");
    let mut separator = ": ";
    while let Some((_, data, after)) = element(rest, "Data") {
        if !data.is_empty() {
            line.push_str(separator);
            line.push_str(data);
            separator = "; ";
        }
        rest = after;
    }
    tidy(&line)
}

/// The first `tag` in `xml`: its attributes, what is in it, and what follows it.
fn element<'a>(xml: &'a str, tag: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let open = format!("<{tag}");
    let mut rest = xml;
    loop {
        rest = &rest[rest.find(&open)? + open.len()..];
        // Not a longer name that only begins like this one.
        if rest.starts_with(['>', '/', ' ']) {
            break;
        }
    }
    let (attributes, after) = rest.split_once('>')?;
    if let Some(attributes) = attributes.strip_suffix('/') {
        return Some((attributes, "", after));
    }
    let (body, after) = after.split_once(&format!("</{tag}>"))?;
    Some((attributes, body, after))
}

/// The value of `name` among `attributes`, in either kind of quotes.
fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let (_, value) = attributes.split_once(&format!(" {name}="))?;
    let quote = value.chars().next().filter(|&c| c == '\'' || c == '"')?;
    value[1..].split_once(quote).map(|(value, _)| value)
}

/// Entities as what they stand for, all on one line, and no longer than [`MOST_LINE`].
fn tidy(text: &str) -> String {
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#13;", " ")
        .replace("&#10;", " ")
        .replace("&amp;", "&");
    let mut line = String::with_capacity(text.len().min(MOST_LINE));
    for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if line.len() + c.len_utf8() > MOST_LINE {
            break;
        }
        line.push(c);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::{MOST_LINE, summary, xpath};

    #[test]
    fn the_query_names_the_providers_and_the_window() {
        assert_eq!(
            xpath(15_000),
            "*[System[Provider[@Name='nvlddmkm' or @Name='amdwddmg' or @Name='amdkmdag' or @Name='Display'] \
             and TimeCreated[timediff(@SystemTime) <= 15000]]]"
        );
        assert!(xpath(1).ends_with("<= 1]]]"));
    }

    #[test]
    fn an_event_is_a_line_without_the_computer() {
        let xml = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System>\
                   <Provider Name='nvlddmkm'/><EventID Qualifiers='49322'>153</EventID><Level>2</Level>\
                   <TimeCreated SystemTime='2000-01-02T03:04:05.0000000Z'/><Computer>private</Computer>\
                   </System><EventData><Data>\\Device\\Video3</Data><Data/><Data Name='why'>a &lt;reset&gt;\r\n\
                   &amp;lt;</Data><Binary>00</Binary></EventData></Event>";
        assert_eq!(
            summary(xml),
            "2000-01-02T03:04:05.0000000Z nvlddmkm id=153 level=2: \\Device\\Video3; a <reset>  &lt;"
        );
    }

    #[test]
    fn what_is_missing_is_a_question_mark() {
        assert_eq!(summary(""), "? ? id=? level=?");
        assert_eq!(
            summary("<Provider Name=\"Display\"/><EventID>4101</EventID>"),
            "? Display id=4101 level=?"
        );
        assert_eq!(summary("<Provider Name='/><Level>2"), "? ? id=? level=?");
    }

    #[test]
    fn a_long_line_is_cut_between_characters() {
        let xml = format!(
            "<EventData><Data>{}</Data></EventData>",
            "é".repeat(MOST_LINE)
        );
        let line = summary(&xml);
        assert!(line.len() <= MOST_LINE && line.len() >= MOST_LINE - 1);
        assert!(line.ends_with('é'));
    }
}
