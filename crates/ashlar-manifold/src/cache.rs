//! Content-addressed, thread-safe geometry evaluation cache for interactive
//! authoring tools, editors, and large multi-part kit assemblies.

use std::collections::HashMap;
use std::sync::Mutex;

use ashlar::{
    Geometry, GeometryMesher, GroupMesh, MeshError, PlacedGeometry, PortalShape, Pose, TriangleMesh,
};

use crate::ManifoldMesher;

/// Hit/miss counters reported by [`CachedMesher::stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Cached `GeometryMesher::mesh` hits.
    pub mesh_hits: u64,
    /// Uncached `GeometryMesher::mesh` evaluations.
    pub mesh_misses: u64,
    /// Cached `GeometryMesher::portals` hits.
    pub portal_hits: u64,
    /// Uncached `GeometryMesher::portals` evaluations.
    pub portal_misses: u64,
    /// Cached `GeometryMesher::mesh_group` hits.
    pub group_hits: u64,
    /// Uncached `GeometryMesher::mesh_group` evaluations.
    pub group_misses: u64,
}

#[derive(Default)]
struct CacheState {
    meshes: HashMap<u64, Vec<(Geometry, Result<TriangleMesh, MeshError>)>>,
    portals: HashMap<u64, Vec<(Geometry, Result<Vec<PortalShape>, MeshError>)>>,
    groups: HashMap<u64, Vec<(Vec<(Geometry, Pose)>, Result<GroupMesh, MeshError>)>>,
    stats: CacheStats,
}

/// Thread-safe content-hashed decorator around any [`GeometryMesher`]
/// (`ManifoldMesher` by default).
///
/// Editing one element in an interactive recipe or world scene re-evaluates
/// only the modified expression while every unchanged part, portal probe, and
/// merge group hits memory in microseconds. Lock acquisition spans only the
/// hash lookup and insertion; C++ solid evaluation runs outside the lock so
/// worker threads evaluate distinct expressions concurrently.
pub struct CachedMesher<M = ManifoldMesher> {
    inner: M,
    state: Mutex<CacheState>,
}

impl Default for CachedMesher<ManifoldMesher> {
    fn default() -> Self {
        Self::new(ManifoldMesher::default())
    }
}

impl<M> CachedMesher<M> {
    /// Wrap `inner` in an empty content-addressed cache.
    #[must_use]
    pub fn new(inner: M) -> Self {
        Self {
            inner,
            state: Mutex::new(CacheState::default()),
        }
    }

    /// Borrow the underlying [`GeometryMesher`].
    #[must_use]
    pub fn inner(&self) -> &M {
        &self.inner
    }

    /// Snapshot current hit/miss counters.
    #[must_use]
    pub fn stats(&self) -> CacheStats {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stats
    }

    /// Number of distinct cached entries across meshes, portals, and groups.
    #[must_use]
    pub fn len(&self) -> usize {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let m: usize = guard.meshes.values().map(Vec::len).sum();
        let p: usize = guard.portals.values().map(Vec::len).sum();
        let g: usize = guard.groups.values().map(Vec::len).sum();
        m + p + g
    }

    /// Whether the cache currently stores zero entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Evict all cached meshes, portals, and groups (preserving hit/miss counters
    /// reset to zero).
    pub fn clear(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = CacheState::default();
    }
}

fn hash_group(solids: &[PlacedGeometry<'_>]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for placed in solids {
        h ^= placed.geometry.content_hash();
        h = h.wrapping_mul(0x0100_0000_01b3);
        h ^= placed.pose.content_hash();
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl<M: GeometryMesher> GeometryMesher for CachedMesher<M> {
    fn mesh(&self, geometry: &Geometry) -> Result<TriangleMesh, MeshError> {
        let key = geometry.content_hash();
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(found) = guard
                .meshes
                .get(&key)
                .and_then(|bucket| bucket.iter().find(|(g, _)| g == geometry))
                .map(|(_, res)| res.clone())
            {
                guard.stats.mesh_hits += 1;
                return found;
            }
            guard.stats.mesh_misses += 1;
        }

        let computed = self.inner.mesh(geometry);

        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let bucket = guard.meshes.entry(key).or_default();
            if !bucket.iter().any(|(g, _)| g == geometry) {
                bucket.push((geometry.clone(), computed.clone()));
            }
        }
        computed
    }

    fn portals(&self, geometry: &Geometry) -> Result<Vec<PortalShape>, MeshError> {
        let key = geometry.content_hash();
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(found) = guard
                .portals
                .get(&key)
                .and_then(|bucket| bucket.iter().find(|(g, _)| g == geometry))
                .map(|(_, res)| res.clone())
            {
                guard.stats.portal_hits += 1;
                return found;
            }
            guard.stats.portal_misses += 1;
        }

        let computed = self.inner.portals(geometry);

        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let bucket = guard.portals.entry(key).or_default();
            if !bucket.iter().any(|(g, _)| g == geometry) {
                bucket.push((geometry.clone(), computed.clone()));
            }
        }
        computed
    }

    fn mesh_group(&self, solids: &[PlacedGeometry<'_>]) -> Result<GroupMesh, MeshError> {
        let key = hash_group(solids);
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(found) = guard
                .groups
                .get(&key)
                .and_then(|bucket| {
                    bucket.iter().find(|(k, _)| {
                        k.len() == solids.len()
                            && k.iter()
                                .zip(solids)
                                .all(|((g, p), s)| g == s.geometry && *p == s.pose)
                    })
                })
                .map(|(_, res)| res.clone())
            {
                guard.stats.group_hits += 1;
                return found;
            }
            guard.stats.group_misses += 1;
        }

        let computed = self.inner.mesh_group(solids);

        {
            let owned_key: Vec<(Geometry, Pose)> = solids
                .iter()
                .map(|s| (s.geometry.clone(), s.pose))
                .collect();
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let bucket = guard.groups.entry(key).or_default();
            if !bucket.iter().any(|(k, _)| k == &owned_key) {
                bucket.push((owned_key, computed.clone()));
            }
        }
        computed
    }
}
