//! Persistence for pools: `~/.omnidrive/pools.json`.

use super::Pool;
use crate::store;
use crate::Result;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PoolFile {
    pools: Vec<Pool>,
}

/// CRUD over the set of pools.
#[derive(Debug, Clone)]
pub struct PoolStore {
    path: PathBuf,
}

impl Default for PoolStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PoolStore {
    pub fn new() -> Self {
        Self {
            path: store::data_dir().join("pools.json"),
        }
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    fn load(&self) -> Vec<Pool> {
        let mut pools = store::read_json::<PoolFile>(&self.path)
            .map(|f| f.pools)
            .unwrap_or_default();
        // a disk can be unplugged between two runs: mark it before handing
        // the pool out, so the UI shows the real state
        for p in &mut pools {
            p.refresh_offline_flags();
        }
        pools
    }

    fn save(&self, pools: &[Pool]) -> Result<()> {
        store::write_json(
            &self.path,
            &PoolFile {
                pools: pools.to_vec(),
            },
        )
    }

    pub fn list(&self) -> Vec<Pool> {
        self.load()
    }

    pub fn get(&self, id: &str) -> Option<Pool> {
        self.load().into_iter().find(|p| p.id == id)
    }

    pub fn save_pool(&self, pool: &Pool) -> Result<()> {
        let mut pool = pool.clone();
        pool.refresh_offline_flags();
        let mut pools = self.load();
        match pools.iter_mut().find(|p| p.id == pool.id) {
            Some(slot) => *slot = pool,
            None => pools.push(pool),
        }
        self.save(&pools)
    }

    pub fn delete_pool(&self, id: &str) -> Result<()> {
        let mut pools = self.load();
        pools.retain(|p| p.id != id);
        self.save(&pools)
    }

    /// Bring every pool back to its duplication level.
    ///
    /// This is what makes files written through a merged mount (or copied in
    /// by hand) appear on the other member disks as well.
    pub fn repair_all(&self) -> usize {
        let mut repaired = 0;
        for pool in self.load() {
            if let Ok(n) = pool.repair() {
                repaired += n;
            }
        }
        repaired
    }
}

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::{Pool, PoolDisk};

    #[test]
    fn crud_roundtrip() {
        let p = std::env::temp_dir().join(format!("omni-poolstore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        let store = PoolStore::at(p.join("pools.json"));

        let mut pool = Pool::new("Media");
        pool.disks.push(PoolDisk::new(
            "d1",
            "Disk 1",
            p.join("disk1"),
        ));
        pool.duplication = 2;
        store.save_pool(&pool).unwrap();

        let loaded = store.get(&pool.id).expect("pool roundtrip");
        assert_eq!(loaded.name, "Media");
        assert_eq!(loaded.duplication, 2);
        assert_eq!(loaded.disks.len(), 1);

        store.delete_pool(&pool.id).unwrap();
        assert!(store.get(&pool.id).is_none());
        let _ = std::fs::remove_dir_all(&p);
    }
}
