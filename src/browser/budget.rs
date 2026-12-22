//! Shared accounting for tree storage, views and background work. This is not
//! the process RSS: leave room for the allocator, SQLite, the desktop and tools.
use super::{Key, message};
use std::ops::{Deref, DerefMut};
use std::path::{Component, Path};
use std::sync::{Arc, LazyLock, Mutex};

const TREE_POOL: usize = 512 * 1024 * 1024;
// Keep in sync with temporary_index's cache_size in KiB.
pub(super) const SQLITE_CACHE: usize = 4 * 1024 * 1024;
static SHARED: LazyLock<Budget> = LazyLock::new(|| Budget::new(TREE_POOL));

#[derive(Debug)]
struct Usage {
    used: usize,
    limit: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Budget(Arc<Mutex<Usage>>);

impl Default for Budget {
    fn default() -> Self {
        SHARED.clone()
    }
}

fn limit_error() -> String {
    message(Key::TreeLimit).to_owned()
}

fn cgroup_available(root: &Path, membership: &str) -> Option<usize> {
    let path = membership.lines().find_map(|s| s.strip_prefix("0::/"))?;
    let mut available = None;
    for parent in Path::new(path).ancestors() {
        if parent
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            continue;
        }
        let dir = root.join(parent);
        let read = |file: &str| {
            std::fs::read_to_string(dir.join(file))
                .ok()?
                .trim()
                .parse::<usize>()
                .ok()
        };
        let Some(current) = read("memory.current") else {
            continue;
        };
        for bound in ["memory.high", "memory.max"].into_iter().filter_map(read) {
            let free = bound.saturating_sub(current);
            available = Some(available.map_or(free, |old: usize| old.min(free)));
        }
    }
    available
}

fn headroom() -> Option<usize> {
    let host = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|info| {
            let line = info.lines().find_map(|s| s.strip_prefix("MemAvailable:"))?;
            line.split_whitespace()
                .next()?
                .parse::<usize>()
                .ok()?
                .checked_mul(1024)
        });
    let group = std::fs::read_to_string("/proc/self/cgroup")
        .ok()
        .and_then(|data| cgroup_available(Path::new("/sys/fs/cgroup"), &data));
    host.into_iter().chain(group).min()
}

impl Budget {
    pub(crate) fn new(limit: usize) -> Self {
        Self(Arc::new(Mutex::new(Usage { used: 0, limit })))
    }

    pub(crate) fn shared() -> Self {
        SHARED.refresh();
        SHARED.clone()
    }

    pub(super) fn refresh(&self) {
        // Only sample from workers. Isolated test pools retain their fixed limits.
        if !Arc::ptr_eq(&self.0, &SHARED.0) {
            return;
        }
        let free = headroom();
        let mut usage = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // Leave most of the available space to users outside the tree pool.
        usage.limit = free.map_or(TREE_POOL, |bytes| {
            TREE_POOL.min(usage.used.saturating_add(bytes / 4))
        });
    }

    pub(crate) fn remaining(&self) -> usize {
        let usage = self.0.lock().unwrap_or_else(|e| e.into_inner());
        usage.limit.saturating_sub(usage.used)
    }

    pub(super) fn reserve(&self, bytes: usize) -> Result<Reservation, String> {
        let mut reservation = Reservation::new(self);
        reservation.grow(bytes)?;
        Ok(reservation)
    }

    pub(crate) fn index_cache(&self) -> Result<Reservation, String> {
        // Leave room for scans of the source trees. Keep at least 16 pages
        // for the private comparison index and fail if even those cannot fit.
        const PAGE: usize = 4096;
        let pages = (self.remaining() / 2 / PAGE).clamp(16, SQLITE_CACHE / PAGE);
        self.reserve(pages * PAGE)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Reservation {
    budget: Budget,
    bytes: usize,
}

impl Reservation {
    pub(super) fn new(budget: &Budget) -> Self {
        Self {
            budget: budget.clone(),
            bytes: 0,
        }
    }

    pub(super) fn budget(&self) -> &Budget {
        &self.budget
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn grow(&mut self, bytes: usize) -> Result<(), String> {
        let mut usage = self.budget.0.lock().unwrap_or_else(|e| e.into_inner());
        if bytes > usage.limit.saturating_sub(usage.used) {
            return Err(limit_error());
        }
        usage.used += bytes;
        self.bytes += bytes;
        Ok(())
    }

    pub(super) fn release(&mut self, bytes: usize) {
        if bytes != 0 {
            self.budget.0.lock().unwrap_or_else(|e| e.into_inner()).used -= bytes;
            self.bytes -= bytes;
        }
    }

    // Account for both allocations during a resize. Never hold the pool lock
    // across an allocation, a database operation or a visitor callback.
    pub(super) fn ensure<T>(&mut self, vec: &mut Vec<T>, target: usize) -> Result<(), String> {
        if target <= vec.capacity() {
            return Ok(());
        }
        let old = vec.capacity() * size_of::<T>();
        let new = target.checked_mul(size_of::<T>()).ok_or_else(limit_error)?;
        self.grow(new)?;
        if vec.try_reserve_exact(target - vec.len()).is_err() {
            self.release(new);
            return Err(limit_error());
        }
        self.release(old);
        let extra = (vec.capacity() - target) * size_of::<T>();
        if extra != 0 {
            self.grow(extra)?;
        }
        Ok(())
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.release(self.bytes);
    }
}

#[derive(Debug)]
pub(super) struct Indices {
    ids: Vec<u32>,
    charge: Reservation,
}

impl Default for Indices {
    fn default() -> Self {
        Self::new(&Budget::default())
    }
}

impl Indices {
    pub(super) fn new(budget: &Budget) -> Self {
        Self {
            ids: Vec::new(),
            charge: Reservation::new(budget),
        }
    }

    pub(super) fn copy_from(&mut self, values: &[u32]) -> Result<(), String> {
        self.charge.ensure(&mut self.ids, values.len())?;
        self.ids.extend_from_slice(values);
        Ok(())
    }

    // Reclaim large unused tails only when a tab becomes inactive. Rebuilding
    // is optional, so keep the old buffer if both copies would not fit.
    pub(super) fn trim(&mut self) {
        if (self.ids.capacity() - self.ids.len()) * size_of::<u32>() >= 256 * 1024 {
            let mut smaller = Self::new(self.charge.budget());
            if smaller.copy_from(&self.ids).is_ok() {
                *self = smaller;
            }
        }
    }

    pub(super) fn push(&mut self, index: usize) -> Result<(), String> {
        let id = u32::try_from(index).map_err(|_| limit_error())?;
        if self.ids.len() == self.ids.capacity() {
            let target = self.ids.len().saturating_mul(2).max(4);
            self.charge.ensure(&mut self.ids, target)?;
        }
        self.ids.push(id);
        Ok(())
    }
}

impl Deref for Indices {
    type Target = [u32];
    fn deref(&self) -> &Self::Target {
        &self.ids
    }
}

impl DerefMut for Indices {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growth_charges_the_transient_peak_and_returns_credit_on_failure_and_drop() {
        let budget = Budget::new(48);
        let worker = budget.reserve(1).unwrap();
        let mut ids = Indices::new(&budget);
        for i in 0..4 {
            ids.push(i).unwrap();
        }
        assert!(ids.push(4).is_err());
        assert_eq!(&*ids, &[0, 1, 2, 3]);
        assert_eq!(budget.remaining(), 31);
        drop(worker);
        ids.push(4).unwrap();
        assert_eq!(budget.remaining(), 16);
        drop(ids);
        assert_eq!(budget.remaining(), 48);
    }

    #[test]
    fn tightest_ancestor_accounts_for_existing_users_and_high_pressure() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let child = dir.join("desktop/app");
        std::fs::create_dir_all(&child).unwrap();
        let free = || cgroup_available(dir, "0::/desktop/app\n");
        assert_eq!(free(), None);
        std::fs::write(child.join("memory.max"), "max\n").unwrap();
        std::fs::write(child.join("memory.current"), "10").unwrap();
        std::fs::write(dir.join("memory.max"), "1000").unwrap();
        std::fs::write(dir.join("memory.current"), "850").unwrap();
        assert_eq!(free(), Some(150));
        std::fs::write(child.join("memory.high"), "40").unwrap();
        assert_eq!(free(), Some(30));
        std::fs::write(child.join("memory.high"), "9").unwrap();
        assert_eq!(free(), Some(0));
    }

    #[test]
    fn inactive_results_can_release_capacity_without_losing_their_order() {
        let pool = Budget::new(4 * 1024 * 1024);
        let mut ids = Indices::new(&pool);
        for i in (0..131073).rev() {
            ids.push(i).unwrap();
        }
        let before = pool.remaining();
        let held = pool.reserve(before).unwrap();
        ids.trim();
        assert_eq!(pool.remaining(), 0);
        drop(held);
        ids.trim();
        assert!(pool.remaining() > before);
        assert!(ids.iter().copied().eq((0..131073).rev()));
    }
}
