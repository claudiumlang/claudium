//! Memory for the compiler itself. A build is over in milliseconds, and much of that went
//! into the system's `malloc` and into 4 KB of fresh memory at a time. Here each thread
//! cuts pieces off a big block and keeps those given back, by size, for itself. Nothing
//! goes back to the system before the end; the language server uses its pieces again.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;

pub struct Heap;

/// Sizes up to 512 in steps of 16, then doubling up to `MOST`.
const LISTS: usize = 33 + 6;
const MOST: usize = 32768;
const FIRST: usize = 256 << 10;
const BLOCK: usize = 2 << 20;

struct Mine {
    at: *mut u8,
    left: usize,
    free: [*mut u8; LISTS],
}
thread_local! {
    // Nothing to drop and nothing to work out first, so using it never allocates.
    static MINE: UnsafeCell<Mine> = const { UnsafeCell::new(Mine { at: null_mut(), left: 0, free: [null_mut(); LISTS] }) };
}

/// Which list a piece belongs to, and its real size. Depends on nothing but what was asked for.
#[inline]
fn list(l: Layout) -> Option<(usize, usize)> {
    let n = l.size();
    if l.align() > 16 || n > MOST {
        None
    } else if n <= 512 {
        let k = n.div_ceil(16).max(1);
        Some((k, k * 16))
    } else {
        let size = n.next_power_of_two();
        Some((33 + (size.trailing_zeros() as usize - 10), size))
    }
}

#[cfg(target_os = "linux")]
fn block(size: usize) -> *mut u8 {
    extern "C" {
        fn mmap(at: *mut u8, size: usize, may: i32, how: i32, file: i32, from: i64) -> *mut u8;
        fn madvise(at: *mut u8, size: usize, what: i32) -> i32;
    }
    unsafe {
        // Read and write; private, no file. Twice as much as needed, as only a block that
        // starts at a multiple of its size can be one big page. The rest is never touched.
        let p = mmap(null_mut(), if size < BLOCK { size } else { 2 * BLOCK }, 3, 0x2 | 0x20, -1, 0);
        if p as isize == -1 || size < BLOCK {
            return if p as isize == -1 { null_mut() } else { p };
        }
        let p = p.add(p.align_offset(BLOCK));
        // Where the system has no big page, it gives small ones as always.
        madvise(p, BLOCK, 14);
        p
    }
}
#[cfg(not(target_os = "linux"))]
fn block(size: usize) -> *mut u8 {
    unsafe { System.alloc(Layout::from_size_align_unchecked(size, 16)) }
}

// Safety: a piece is on a list or in use, never both, and is as big and as aligned as
// everything that maps to its list. Lists belong to one thread; a piece given back by
// another thread moves to that one.
unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let Some((k, size)) = list(l) else { return System.alloc(l) };
        MINE.with(|m| {
            let m = &mut *m.get();
            let p = m.free[k];
            if !p.is_null() {
                m.free[k] = *(p as *mut *mut u8);
                return p;
            }
            if m.left < size {
                // Threads that help for a moment get along with little.
                let much = if m.at.is_null() { FIRST } else { BLOCK };
                let p = block(much);
                if p.is_null() {
                    return p;
                }
                (m.at, m.left) = (p, much);
            }
            let p = m.at;
            m.at = p.add(size);
            m.left -= size;
            p
        })
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if list(l).is_none() {
            return System.alloc_zeroed(l);
        }
        let p = self.alloc(l);
        if !p.is_null() {
            p.write_bytes(0, l.size());
        }
        p
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let Some((k, _)) = list(l) else { return System.dealloc(p, l) };
        MINE.with(|m| {
            let m = &mut *m.get();
            *(p as *mut *mut u8) = m.free[k];
            m.free[k] = p;
        })
    }
    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(n, l.align());
        match (list(l), list(new)) {
            (None, None) => System.realloc(p, l, n),
            (Some(a), Some(b)) if a == b => p,
            _ => {
                let q = self.alloc(new);
                if !q.is_null() {
                    std::ptr::copy_nonoverlapping(p, q, l.size().min(n));
                    self.dealloc(p, l);
                }
                q
            }
        }
    }
}
