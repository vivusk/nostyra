//! Raw core memory of a running session: the `SET_MEMORY_MAPS` copy and
//! `retro_get_memory_data/size`. Achievements read the console's memory through
//! these (rcheevos `rc_libretro`); battery SRAM / RTC / system RAM slices go through
//! the same lookup.

use std::ffi::c_uint;
use std::rc::Rc;

use crate::core_session::CoreSession;
use crate::memory_map_snapshot::MemoryMapSnapshot;

/// Brings a part of a core's memory up to date: the buffer's id, the first byte, and how many.
pub type MemoryPreparer = Rc<dyn Fn(c_uint, usize, usize)>;

impl CoreSession {
    /// The core's latest `SET_MEMORY_MAPS` (deep copy); `None` if it never sent one.
    /// Compare [`MemoryMapSnapshot::generation`] to notice a re-sent map.
    pub fn memory_maps(&self) -> Option<&MemoryMapSnapshot> {
        self.ctx().memory_maps.as_ref()
    }

    /// `retro_get_memory_data/size(id)` (`RETRO_MEMORY_*`); `None` when the core
    /// reports no buffer or size 0. The pointer stays owned by the core: valid while
    /// the game is loaded, and the buffer may move or resize between frames (re-query).
    pub fn memory_info(&self, id: c_uint) -> Option<(*mut u8, usize)> {
        // SAFETY: plain queries on the loaded core; nothing is dereferenced here.
        let (data, size) = unsafe {
            (
                (self.core.get_memory_data)(id),
                (self.core.get_memory_size)(id),
            )
        };
        (!data.is_null() && size != 0).then_some((data.cast::<u8>(), size))
    }

    /// [`Self::memory_info`] for a caller that only asks where the buffer is, or reads it
    /// through [`Self::memory_preparer`]: what is in it may be out of date, but a core that
    /// completes its memory in the background need not be waited for.
    pub fn memory_place(&self, id: c_uint) -> Option<(*mut u8, usize)> {
        let Some(memory) = self.core.prepared_memory else {
            return self.memory_info(id);
        };
        // SAFETY: a plain query on the loaded core; nothing is dereferenced here.
        let place = unsafe { (memory.place)(id) };
        (!place.data.is_null() && place.size != 0).then_some((place.data.cast(), place.size))
    }

    /// What to call before some bytes of a buffer from [`Self::memory_place`] are read.
    /// `None` for cores that do not have the function, whose memory is always up to date. Our
    /// own cores all have it; in most of them it does nothing.
    /// Does nothing once the session is gone.
    pub fn memory_preparer(&self) -> Option<MemoryPreparer> {
        self.prepare.get()?;
        let prepare = self.prepare.clone();
        Some(Rc::new(move |id, offset, length| {
            if let Some(prepare) = prepare.get() {
                // SAFETY: the core is loaded, or there would be no function; it checks the
                // range itself. `Rc` keeps this on the session's thread.
                unsafe { prepare(id, offset, length) };
            }
        }))
    }

    /// [`Self::memory_info`] as a slice, exclusively borrowed through `&mut self`.
    pub(crate) fn memory_mut(&mut self, id: c_uint) -> Option<&mut [u8]> {
        let (data, size) = self.memory_info(id)?;
        // SAFETY: `size` bytes at `data`, owned by the core for the session; no other
        // reference exists while `&mut self` is held.
        Some(unsafe { std::slice::from_raw_parts_mut(data, size) })
    }
}

#[cfg(test)]
#[path = "core_session_memory_access_tests.rs"]
mod tests;
