use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::heap::{Handle, with_heap};

pub type Thread = u64;

struct ReleaseOnExit;

impl Drop for ReleaseOnExit {
    fn drop(&mut self) {
        let thread = current_thread();
        with_heap(|h| h.references.forget_thread(thread));
    }
}

thread_local! {
    static THREAD: Cell<Thread> = const { Cell::new(0) };
    static RELEASE_ON_EXIT: ReleaseOnExit = const { ReleaseOnExit };
}

pub fn current_thread() -> Thread {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    THREAD.with(|thread| {
        if thread.get() == 0 {
            thread.set(NEXT.fetch_add(1, Ordering::Relaxed));
            let _ = RELEASE_ON_EXIT.try_with(|_| ());
        }
        thread.get()
    })
}

type Frame = Vec<Handle>;

#[derive(Default)]
pub struct References {
    local: HashMap<Thread, Vec<Frame>>,
    counted: HashMap<Handle, usize>,
}

impl References {
    fn frames(&mut self, thread: Thread) -> &mut Vec<Frame> {
        self.local.entry(thread).or_insert_with(|| vec![Frame::new()])
    }

    pub fn add_local(&mut self, thread: Thread, handle: Handle) {
        if let Some(frame) = self.frames(thread).last_mut() {
            frame.push(handle);
        }
    }

    pub fn delete_local(&mut self, thread: Thread, handle: Handle) {
        if let Some(frame) = self.frames(thread).last_mut()
            && let Some(at) = frame.iter().rposition(|&held| held == handle)
        {
            frame.swap_remove(at);
        }
    }

    pub fn push_frame(&mut self, thread: Thread) {
        self.frames(thread).push(Frame::new());
    }

    pub fn pop_frame(&mut self, thread: Thread) {
        let frames = self.frames(thread);
        if frames.len() > 1 {
            frames.pop();
        }
    }

    pub fn inside_a_call(&mut self, thread: Thread) -> bool {
        self.frames(thread).len() > 1
    }

    pub fn forget_thread(&mut self, thread: Thread) {
        self.local.remove(&thread);
    }

    pub fn hold(&mut self, handle: Handle) {
        *self.counted.entry(handle).or_default() += 1;
    }

    pub fn release(&mut self, handle: Handle) {
        if let Some(count) = self.counted.get_mut(&handle) {
            *count -= 1;
            if *count == 0 {
                self.counted.remove(&handle);
            }
        }
    }

    pub fn all(&self) -> impl Iterator<Item = Handle> {
        self.local.values().flatten().flatten().chain(self.counted.keys()).copied()
    }
}
