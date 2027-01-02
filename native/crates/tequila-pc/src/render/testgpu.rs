//! The card for the renderer's tests: a device, a direct queue, and buffers read and written through it.
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_1;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

pub(crate) struct Gpu {
    pub(crate) device: ID3D12Device,
    pub(crate) queue: ID3D12CommandQueue,
}

pub(crate) fn committed(device: &ID3D12Device, heap: D3D12_HEAP_TYPE, bytes: u64, flags: D3D12_RESOURCE_FLAGS) -> ID3D12Resource {
    let mut r: Option<ID3D12Resource> = None;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let state = match heap {
        D3D12_HEAP_TYPE_READBACK => D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_HEAP_TYPE_UPLOAD => D3D12_RESOURCE_STATE_GENERIC_READ,
        _ => D3D12_RESOURCE_STATE_COMMON,
    };
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() }, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }
        .expect("a buffer");
    r.expect("a buffer")
}

pub(crate) fn texture_2d(device: &ID3D12Device, width: u64, height: u32, mips: u16, format: u32) -> ID3D12Resource {
    let mut r: Option<ID3D12Resource> = None;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width,
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: mips,
        Format: DXGI_FORMAT(format as i32),
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_NONE,
        ..Default::default()
    };
    // SAFETY: a plain committed texture in COMMON state for copy/DirectStorage destination.
    unsafe {
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut r,
        )
    }
    .expect("a 2D texture");
    r.expect("a 2D texture")
}

/// `TEQUILA_TEST_CARD`: the card with this in its name, where a PC has several; else Windows' own choice.
fn named() -> Option<windows::Win32::Graphics::Dxgi::IDXGIAdapter1> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    let name = std::env::var("TEQUILA_TEST_CARD").ok()?.to_lowercase();
    // SAFETY: plain queries.
    unsafe {
        let all: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..).map_while(|i| all.EnumAdapters1(i).ok()).find(|a| a.GetDesc1().is_ok_and(|d| String::from_utf16_lossy(&d.Description).to_lowercase().contains(&name)))
    }
}

impl Gpu {
    /// `None` without a card (the test passes by).
    pub(crate) fn get() -> Option<Gpu> {
        // SAFETY: plain creations.
        unsafe {
            if std::env::var("TEQUILA_D3D_DEBUG").is_ok_and(|v| v == "1") {
                let mut debug: Option<ID3D12Debug1> = None;
                if D3D12GetDebugInterface(&mut debug).is_ok()
                    && let Some(d) = debug
                {
                    d.EnableDebugLayer();
                }
            }
            let mut device: Option<ID3D12Device> = None;
            match named() {
                Some(card) => D3D12CreateDevice(&card, D3D_FEATURE_LEVEL_12_1, &mut device),
                None => D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_1, &mut device),
            }
            .ok()?;
            let device = device?;
            crate::d3d::tests::keep(&device);
            super::cvv::tried(&device);
            // (So that all that the tests record has it: `TEQUILA_TRAIL=1`.)
            if std::env::var("TEQUILA_TRAIL").is_ok_and(|v| v == "1") {
                super::trail::start(&device);
            }
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).ok()?;
            Some(Gpu { device, queue })
        }
    }

    /// Records with `f`, runs it and waits for it.
    pub(crate) fn run(&self, f: impl FnOnce(&ID3D12GraphicsCommandList7)) {
        // SAFETY: a list of our own, run to its end before its allocator goes.
        unsafe {
            let a: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("allocator");
            let l: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &a, None).expect("list");
            let l: ID3D12GraphicsCommandList7 = l.cast().expect("list 7");
            f(&l);
            l.Close().expect("the list closes");
            self.execute(&l);
        }
    }

    /// Runs a closed list and waits for it.
    pub(crate) fn execute(&self, l: &ID3D12GraphicsCommandList7) {
        self.execute_on(&self.queue, l);
    }

    /// The same for one for dispatches, on a queue for those.
    pub(crate) fn execute_beside(&self, l: &ID3D12GraphicsCommandList7) {
        // SAFETY: a plain creation.
        let queue = unsafe { self.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() }) };
        self.execute_on(&queue.expect("a queue for dispatches"), l);
    }

    fn execute_on(&self, queue: &ID3D12CommandQueue, l: &ID3D12GraphicsCommandList7) {
        super::mapper::tests::before(&self.device, queue);
        // SAFETY: the caller's list; nothing goes before it has run.
        unsafe {
            queue.ExecuteCommandLists(&[Some(l.cast().expect("a list"))]);
            let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("fence");
            queue.Signal(&fence, 1).expect("signal");
            fence.SetEventOnCompletion(1, Default::default()).expect("wait");
            self.device.GetDeviceRemovedReason().expect("the device is there");
        }
    }

    /// What the debug layer has said since the last call (warnings and errors), and why the device went if it did. Empty without the layer.
    pub(crate) fn complaints(&self) -> Vec<String> {
        let mut all = Vec::new();
        // SAFETY: plain queries of the info queue; a message is read into memory of the size it asks for, aligned for it.
        unsafe {
            if let Ok(q) = self.device.cast::<ID3D12InfoQueue>() {
                for i in 0..q.GetNumStoredMessages() {
                    let mut len = 0usize;
                    let _ = q.GetMessage(i, None, &mut len);
                    let mut memory = vec![0u64; len.div_ceil(8)];
                    let m = memory.as_mut_ptr().cast::<D3D12_MESSAGE>();
                    if q.GetMessage(i, Some(m), &mut len).is_ok() && (*m).Severity.0 <= D3D12_MESSAGE_SEVERITY_WARNING.0 {
                        let said = std::slice::from_raw_parts((*m).pDescription, (*m).DescriptionByteLength.saturating_sub(1));
                        all.push(String::from_utf8_lossy(said).chars().take(900).collect());
                    }
                }
                q.ClearStoredMessages();
            }
            if let Err(e) = self.device.GetDeviceRemovedReason() {
                all.push(format!("the device is gone: {e}"));
            }
        }
        all
    }

    /// Copies rows of `pitch` bytes from a buffer into a texture at home, or from it.
    pub(crate) fn copy_rows(&self, texture: &ID3D12Resource, buffer: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], pitch: u32, into: bool) {
        let whole = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer nobody releases.
            pResource: unsafe { std::mem::transmute_copy(r) },
            Type: kind,
            Anonymous: what,
        };
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: size[0], Height: size[1], Depth: 1, RowPitch: pitch },
        };
        let t = whole(texture, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let b = whole(buffer, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        let (to, from) = if into { (&t, &b) } else { (&b, &t) };
        // SAFETY: the caller's rows lie inside the buffer.
        self.run(|l| unsafe { l.CopyTextureRegion(to, 0, 0, 0, from, None) });
    }

    pub(crate) fn read_buffer(&self, from: &ID3D12Resource, at: u64, len: u64) -> Vec<u8> {
        let to = committed(&self.device, D3D12_HEAP_TYPE_READBACK, len, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: a copy inside both buffers; read when it has run.
        unsafe {
            self.run(|l| l.CopyBufferRegion(&to, 0, from, at, len));
            let mut p = std::ptr::null_mut();
            to.Map(0, None, Some(&mut p)).expect("mapped");
            std::slice::from_raw_parts(p.cast::<u8>(), len as usize).to_vec()
        }
    }

    pub(crate) fn write_buffer(&self, to: &ID3D12Resource, at: u64, bytes: &[u8]) {
        let from = committed(&self.device, D3D12_HEAP_TYPE_UPLOAD, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: as above.
        unsafe {
            let mut p = std::ptr::null_mut();
            from.Map(0, None, Some(&mut p)).expect("mapped");
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len());
            self.run(|l| l.CopyBufferRegion(to, at, &from, 0, bytes.len() as u64));
        }
    }
}
