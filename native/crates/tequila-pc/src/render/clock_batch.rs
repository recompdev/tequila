//! Direct queue timestamps: keep all EndQuery calls at the original sites,
//! move only the readbacks behind the lists in the *same* ExecuteCommandLists.
//! List numbers are recycled in arbitrary order, so joining ranges across
//! lists could read unissued queries. Keep each range exact.
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

use super::{Clock, LISTS, MARKS, lock};

struct Reader {
    list: ID3D12GraphicsCommandList,
    allocator: ID3D12CommandAllocator,
}

pub(super) struct Resolves {
    device: ID3D12Device,
    spare: Mutex<Vec<Reader>>,
    // The first measured list owns the reader. Its slot cannot be reused
    // until the submission's original fence(s) have completed.
    owners: Box<[Mutex<Option<Reader>>]>,
    groups: AtomicU64,
    lists: AtomicU64,
    skipped: AtomicU64,
}

impl Resolves {
    pub(super) fn new(device: &ID3D12Device) -> Self {
        Self {
            device: device.clone(),
            spare: Mutex::default(),
            owners: (0..LISTS).map(|_| Mutex::default()).collect(),
            groups: AtomicU64::default(),
            lists: AtomicU64::default(),
            skipped: AtomicU64::default(),
        }
    }

    fn record(&self, clock: &Clock, ran: &[(usize, Vec<u64>)]) -> windows::core::Result<Reader> {
        let spare = lock(&self.spare).pop();
        // SAFETY: readers enter spare only after the landing of the whole
        // group. Each nonempty entry names its own EndQuery sequence, which
        // is ahead of this list on this direct queue.
        unsafe {
            let reader = if let Some(reader) = spare {
                reader.allocator.Reset()?;
                reader.list.Reset(&reader.allocator, None)?;
                reader
            } else {
                let ty = D3D12_COMMAND_LIST_TYPE_DIRECT;
                let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(ty)?;
                let list = self.device.CreateCommandList(0, ty, &allocator, None)?;
                Reader { list, allocator }
            };
            for (slot, marks) in ran.iter().filter(|(_, marks)| !marks.is_empty()) {
                let first = (slot * MARKS) as u32;
                reader.list.ResolveQueryData(
                    &clock.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, (marks.len() + 1) as u32, &clock.answers, u64::from(first) * 8,
                );
            }
            reader.list.Close()?;
            Ok(reader)
        }
    }

    pub(super) fn retire(&self, slot: usize) {
        let Some(owner) = self.owners.get(slot) else { return };
        let Some(reader) = lock(owner).take() else { return };
        let mut spare = lock(&self.spare);
        if spare.len() < 64 {
            spare.push(reader);
        }
    }

    pub(super) fn counts(&self) -> (u64, u64, u64) {
        (self.groups.swap(0, Relaxed), self.lists.swap(0, Relaxed), self.skipped.swap(0, Relaxed))
    }
}

impl Clock {
    /// ran may already contain prefixes sent by previous flushes. Never
    /// re-resolve them, even if they are going to land on the same fence.
    pub(in super::super) fn resolve_direct(&self, group: &mut Vec<Option<ID3D12CommandList>>, ran: &mut [(usize, Vec<u64>)]) {
        let Some(batch) = &self.batch else { return };
        let Some(start) = ran.len().checked_sub(group.len()) else {
            // Do not feed stale GPU times to the reporter if a new submission
            // path forgets to put a list in the batch before flushing it.
            for (_, marks) in ran.iter_mut() { marks.clear(); }
            batch.skipped.fetch_add(1, Relaxed);
            tracing::warn!("PC renderer: missing timestamp group metadata");
            return;
        };
        let sent = &mut ran[start..];
        let Some(&(anchor, _)) = sent.iter().find(|(_, marks)| !marks.is_empty()) else { return };
        match batch.record(self, sent) {
            Ok(reader) => {
                let mut owner = lock(&batch.owners[anchor]);
                if owner.is_none() {
                    group.push(Some(reader.list.clone().into()));
                    *owner = Some(reader);
                    batch.groups.fetch_add(1, Relaxed);
                    batch.lists.fetch_add(sent.iter().filter(|(_, marks)| !marks.is_empty()).count() as u64, Relaxed);
                    return;
                }
                tracing::warn!("PC renderer: duplicate clock slot {anchor}");
            }
            Err(why) => {
                if batch.skipped.load(Relaxed) == 0 {
                    tracing::warn!(%why, "PC renderer: skipping timestamps for this direct group");
                }
            }
        }
        // Allocation, reset or close failure must not discard engine commands.
        for (_, marks) in sent { marks.clear(); }
        batch.skipped.fetch_add(1, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Open, super::testgpu::Gpu};
    use windows::core::Interface;

    #[test]
    fn sparse_direct_resolves_keep_prefixes_and_reuse_only_after_completion() {
        let Some(gpu) = Gpu::get() else { return };
        let mut clock = Clock::new(&gpu.device).unwrap();
        clock.batch = Some(Resolves::new(&gpu.device));
        let batch = clock.batch.as_ref().unwrap();
        // SAFETY: this test owns the allocator, lists and queue until the wait
        // below. No reader or query slot is reused between the two submissions.
        unsafe {
            let ty = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let fence: ID3D12Fence = gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            for frame in 1..=4 {
                let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(ty).unwrap();
                let mut ran = Vec::new();
                for slots in [[11, 0, 7], [8, 41, 101]] {
                    let mut group = Vec::new();
                    for number in slots {
                        let list: ID3D12GraphicsCommandList = gpu.device.CreateCommandList(0, ty, &allocator, None).unwrap();
                        let mut open = Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), crumbs: Vec::new(),
                            behind: 0, leads: None, traces: false, touch: None, holds: Vec::new() };
                        if number != 0 {
                            clock.mark(&mut open, 13, || "start".into());
                            clock.mark(&mut open, 15, || "end".into());
                        }
                        clock.close(&mut open);
                        list.Close().unwrap();
                        group.push(Some(list.into()));
                        ran.push((number, open.marks));
                    }
                    clock.resolve_direct(&mut group, &mut ran);
                    assert_eq!(group.len(), 4);
                    assert!(lock(&batch.owners[slots[0]]).is_some());
                    gpu.queue.ExecuteCommandLists(&group);
                }
                assert!(lock(&batch.spare).is_empty());
                gpu.queue.Signal(&fence, frame).unwrap();
                fence.SetEventOnCompletion(frame, Default::default()).unwrap();
                gpu.device.GetDeviceRemovedReason().unwrap();
                for (slot, marks) in ran.iter().rev() {
                    clock.landed(0, *slot, marks);
                }
                assert_eq!(lock(&batch.spare).len(), 2);
                assert_eq!(batch.counts(), (2, 5, 0));
                let mut sums = lock(&clock.sums);
                assert_eq!(sums.spans.len(), 5);
                assert!(sums.spans.iter().all(|span| span.from > 0 && span.to >= span.from));
                assert_eq!(sums.without, 1);
                *sums = Default::default();
            }
        }
        let messages = gpu.complaints();
        assert!(messages.is_empty(), "{}", messages.join(" | "));
        eprintln!("native_next_trace groups=8 measured=20 unmarked=4 readers=2");
    }
}
