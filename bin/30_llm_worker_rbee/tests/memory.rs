//! What a model holds after its answers

mod common;

use candle_core::Device;
use common::{logits, tokens, Tiny};
use llm_worker_rbee::backend::model::LanguageModel;
use rbee_contract::SUPPORTED_ARCHITECTURES;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    /// Bytes that this thread took and did not give back. The threads of the math library have buffers of their own.
    static HELD: Cell<isize> = const { Cell::new(0) };
}

fn held() -> isize {
    HELD.get()
}

// SAFETY: it only passes on to the allocator of the system.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.set(HELD.get() + layout.size() as isize);
        // SAFETY: as the caller promised
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        HELD.set(HELD.get() - layout.size() as isize);
        // SAFETY: as the caller promised
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn prompts_of_many_lengths_leave_no_memory_behind() {
    let tokens = tokens(120);
    for architecture in SUPPORTED_ARCHITECTURES {
        let mut model = Tiny::new(architecture).load(&Device::Cpu, 512).unwrap();
        logits(&mut model, &tokens, 120);
        let full = held();
        model.reset();
        let empty = held();
        // Two layers with 120 keys and values of 16 numbers each
        assert!(full - empty >= 2 * 2 * 120 * 16 * 4, "{architecture}: a reset frees {}", full - empty);

        for length in 20..120 {
            logits(&mut model, &tokens[..length], 120);
        }
        model.reset();
        let grown = held() - empty;
        // One mask of each length would be 550 KB. A little is for work handed to other threads.
        assert!(grown < 100_000, "{architecture}: {grown} bytes more");
    }
}
