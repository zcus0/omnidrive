//! A chunk cache between the filesystem and a backend.
//!
//! Reading a 4 GB video through a mount issues thousands of small reads. Without
//! a cache every one of them would hit the network. This keeps fixed-size chunks
//! in memory up to a byte budget, evicting least-recently-used.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

/// The unit of caching, in bytes. Big enough to amortise a request, small enough
/// that seeking in a large file does not pull gigabytes.
pub const CHUNK: u64 = 128 * 1024;

#[derive(Debug, Clone)]
struct Chunk {
    data: Vec<u8>,
    used_at: u64,
}

/// Thread-safe LRU chunk cache shared by every open handle of one mount.
#[derive(Clone)]
pub struct ChunkCache {
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    /// (path, chunk index) -> chunk
    map: HashMap<(String, u64), Chunk>,
    bytes: u64,
    max_bytes: u64,
    tick: u64,
    hits: u64,
    misses: u64,
}

impl std::fmt::Debug for ChunkCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let i = self.inner.lock();
        f.debug_struct("ChunkCache")
            .field("bytes", &i.bytes)
            .field("max_bytes", &i.max_bytes)
            .field("entries", &i.map.len())
            .finish()
    }
}

impl ChunkCache {
    pub fn new(max_bytes: u64) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                map: HashMap::new(),
                bytes: 0,
                max_bytes,
                tick: 0,
                hits: 0,
                misses: 0,
            })),
        }
    }

    pub fn bytes(&self) -> u64 {
        self.inner.lock().bytes
    }

    /// (hits, misses) since the mount started.
    pub fn stats(&self) -> (u64, u64) {
        let i = self.inner.lock();
        (i.hits, i.misses)
    }

    fn next_tick(i: &mut Inner) -> u64 {
        i.tick += 1;
        i.tick
    }

    /// Read `buf.len()` bytes at `offset`, pulling from the cache and calling
    /// `fetch` for any chunk not present.
    pub fn read_range<F>(&self, path: &str, offset: u64, buf: &mut [u8], fetch: F) -> omni_core::Result<usize>
    where
        F: Fn(u64, u64) -> omni_core::Result<Vec<u8>>,
    {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut done = 0usize;
        while done < buf.len() {
            let pos = offset + done as u64;
            let idx = pos / CHUNK;
            let within = (pos % CHUNK) as usize;

            let chunk = {
                let mut i = self.inner.lock();
                let tick = Self::next_tick(&mut i);
                let key = (path.to_string(), idx);
                let hit = i.map.get_mut(&key).map(|c| {
                    c.used_at = tick;
                    c.data.clone()
                });
                match hit {
                    Some(data) => {
                        i.hits += 1;
                        Some(data)
                    }
                    None => {
                        i.misses += 1;
                        None
                    }
                }
            };
            let chunk = match chunk {
                Some(c) => c,
                None => {
                    let data = fetch(idx * CHUNK, CHUNK)?;
                    if data.is_empty() {
                        return Ok(done);
                    }
                    self.insert(path, idx, data.clone());
                    data
                }
            };
            if within >= chunk.len() {
                return Ok(done);
            }
            let n = (chunk.len() - within).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&chunk[within..within + n]);
            done += n;
        }
        Ok(done)
    }

    fn insert(&self, path: &str, idx: u64, data: Vec<u8>) {
        let mut i = self.inner.lock();
        let tick = Self::next_tick(&mut i);
        let len = data.len() as u64;
        if len > i.max_bytes {
            // A single chunk larger than the whole budget is not worth caching.
            return;
        }
        if let Some(old) = i.map.insert(
            (path.to_string(), idx),
            Chunk {
                data,
                used_at: tick,
            },
        ) {
            i.bytes = i.bytes.saturating_sub(old.data.len() as u64);
        }
        i.bytes += len;
        Self::evict(&mut i);
    }

    fn evict(i: &mut Inner) {
        while i.bytes > i.max_bytes && !i.map.is_empty() {
            let victim = i
                .map
                .iter()
                .min_by_key(|(_, c)| c.used_at)
                .map(|(k, _)| k.clone());
            let Some(k) = victim else { break };
            if let Some(c) = i.map.remove(&k) {
                i.bytes = i.bytes.saturating_sub(c.data.len() as u64);
            }
        }
    }

    /// Drop everything for one path (after a write).
    pub fn invalidate(&self, path: &str) {
        let mut i = self.inner.lock();
        let keys: Vec<_> = i
            .map
            .keys()
            .filter(|(p, _)| p == path)
            .cloned()
            .collect();
        for k in keys {
            if let Some(c) = i.map.remove(&k) {
                i.bytes = i.bytes.saturating_sub(c.data.len() as u64);
            }
        }
    }

    pub fn clear(&self) {
        let mut i = self.inner.lock();
        i.map.clear();
        i.bytes = 0;
    }

    /// Write back a partial chunk, keeping the cache coherent with the backend.
    pub fn update(&self, path: &str, offset: u64, data: &[u8]) {
        let mut i = self.inner.lock();
        let tick = Self::next_tick(&mut i);
        let idx = offset / CHUNK;
        let within = (offset % CHUNK) as usize;
        let key = (path.to_string(), idx);
        if let Some(c) = i.map.get_mut(&key) {
            let end = (within + data.len()).min(c.data.len());
            if within < c.data.len() {
                c.data[within..end].copy_from_slice(&data[..end - within]);
                c.used_at = tick;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fetch_from(data: &'static [u8]) -> impl Fn(u64, u64) -> omni_core::Result<Vec<u8>> {
        move |off, len| {
            let start = (off as usize).min(data.len());
            let end = (start + len as usize).min(data.len());
            Ok(data[start..end].to_vec())
        }
    }

    #[test]
    fn reads_across_chunk_boundaries() {
        let data: &'static [u8] = Box::leak(vec![7u8; (CHUNK * 3) as usize].into_boxed_slice());
        let c = ChunkCache::new(CHUNK * 4);
        let mut buf = vec![0u8; 10];
        // Straddles the boundary between chunk 0 and 1.
        let n = c
            .read_range("f", CHUNK - 5, &mut buf, fetch_from(data))
            .unwrap();
        assert_eq!(n, 10);
        assert_eq!(buf, vec![7u8; 10]);
    }

    #[test]
    fn second_read_of_the_same_range_is_a_hit() {
        let data: &'static [u8] = Box::leak(vec![1u8; CHUNK as usize].into_boxed_slice());
        let c = ChunkCache::new(CHUNK * 2);
        let mut a = vec![0u8; 100];
        c.read_range("f", 0, &mut a, fetch_from(data)).unwrap();
        let mut b = vec![0u8; 100];
        c.read_range("f", 0, &mut b, fetch_from(data)).unwrap();
        let (hits, misses) = c.stats();
        assert_eq!(misses, 1);
        assert_eq!(hits, 1);
    }

    #[test]
    fn eviction_respects_the_byte_budget() {
        let data: &'static [u8] =
            Box::leak(vec![3u8; (CHUNK * 10) as usize].into_boxed_slice());
        let c = ChunkCache::new(CHUNK * 2);
        for i in 0..6u64 {
            let mut buf = vec![0u8; 16];
            c.read_range("f", i * CHUNK, &mut buf, fetch_from(data)).unwrap();
        }
        assert!(c.bytes() <= CHUNK * 2, "cache grew to {}", c.bytes());
    }

    #[test]
    fn invalidation_drops_only_that_path() {
        let data: &'static [u8] = Box::leak(vec![1u8; CHUNK as usize].into_boxed_slice());
        let c = ChunkCache::new(CHUNK * 8);
        let mut buf = vec![0u8; 8];
        c.read_range("a", 0, &mut buf, fetch_from(data)).unwrap();
        c.read_range("b", 0, &mut buf, fetch_from(data)).unwrap();
        c.invalidate("a");
        assert_eq!(c.bytes(), CHUNK);
    }

    #[test]
    fn reading_past_the_end_returns_short() {
        let data: &'static [u8] = b"short";
        let c = ChunkCache::new(CHUNK);
        let mut buf = vec![0u8; 100];
        let n = c.read_range("f", 0, &mut buf, fetch_from(data)).unwrap();
        assert_eq!(n, 5);
    }

    #[test]
    fn a_piecewise_update_edits_the_cached_chunk() {
        let data: &'static [u8] = Box::leak(vec![0u8; CHUNK as usize].into_boxed_slice());
        let c = ChunkCache::new(CHUNK * 2);
        let mut buf = vec![0u8; 4];
        c.read_range("f", 0, &mut buf, fetch_from(data)).unwrap();
        c.update("f", 2, &[9, 9]);
        let mut out = vec![0u8; 4];
        c.read_range("f", 0, &mut out, |_, _| Ok(Vec::new())).unwrap();
        assert_eq!(out, vec![0, 0, 9, 9]);
    }

    #[test]
    fn zero_length_read_is_free() {
        let c = ChunkCache::new(CHUNK);
        let mut buf: Vec<u8> = Vec::new();
        assert_eq!(c.read_range("f", 0, &mut buf, |_, _| Ok(vec![])).unwrap(), 0);
    }

    #[test]
    fn clear_empties_the_cache() {
        let data: &'static [u8] = Box::leak(vec![1u8; CHUNK as usize].into_boxed_slice());
        let c = ChunkCache::new(CHUNK * 4);
        let mut buf = vec![0u8; 8];
        c.read_range("f", 0, &mut buf, fetch_from(data)).unwrap();
        c.clear();
        assert_eq!(c.bytes(), 0);
    }
}
