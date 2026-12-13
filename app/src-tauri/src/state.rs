//! Shared app state managed by Tauri.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use rusqlite::Connection;
use stl_core::vtree::Counts;
use stl_core::vtree::dupes::{Archive, Set, group};
use stl_core::vtree::filter::Shown;
use stl_core::vtree::hide::counts_visible;
use stl_core::vtree::tags::UserTags;
use stl_index::{config, db};

use crate::browse::{Hide, View, Views, build_views};
use crate::thumbs::ThumbService;
use crate::update::UpdateInfo;

/// What Find duplicates compares: every listed archive and the groups of identical ones.
pub struct Dupes {
    pub archives: Vec<Archive>,
    pub sets: Vec<Set>,
    /// An archive by its Files-view node key.
    pub by_key: HashMap<String, usize>,
}

pub struct AppState {
    pub db: Mutex<Connection>,
    pub app_dir: PathBuf,
    /// Both view trees, built on first use and replaced after each index run.
    views: RwLock<Option<Arc<Views>>>,
    /// The Models and Files counts with hidden items left out, per view, tagged with the views
    /// they were computed for (a `Weak`, so the address can't be reused) and the hidden keys' fingerprint, so a rebuilt view
    /// or any change to what is hidden makes them stale on its own.
    pruned: Mutex<[Option<(Weak<Views>, u64, Arc<Vec<Counts>>)>; 2]>,
    /// The archives with their members' sizes and CRCs and the contents two or more of them share,
    /// built on the first Find duplicates and tagged with the views they were built for, like `pruned`.
    dupes: Mutex<Option<(Weak<Views>, Arc<Dupes>)>>,
    /// Set while an index run is in progress.
    indexing: Arc<AtomicBool>,
    /// Set while an Extract to… runs.
    extracting: Arc<AtomicBool>,
    /// Set to stop the running index after its current source; cleared when a run starts.
    pub cancel_index: Arc<AtomicBool>,
    /// Set to stop the running Extract to…; cleared when one starts.
    pub cancel_extract: Arc<AtomicBool>,
    /// Started at app setup (it needs the app handle for its events).
    pub thumbs: OnceLock<ThumbService>,
    /// The file endings the views list, from `config.yaml` (read once, at startup).
    pub shown: Shown,
    /// Why `config.yaml` was ignored, if it was.
    pub config_warning: Option<String>,
    /// Look for a newer release at startup (`check_for_updates` in `config.yaml`).
    pub check_for_updates: bool,
    /// The update the startup check offered, for Skip this version and Update now.
    pub update: Mutex<Option<UpdateInfo>>,
    /// Set to stop the running Update now download; cleared when one starts.
    pub cancel_update: AtomicBool,
}

/// Held by the one running index (or extraction); clears its busy flag when dropped (also on
/// panic).
pub struct IndexGuard(Arc<AtomicBool>);

impl Drop for IndexGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl AppState {
    /// Open `<app_dir>/index.db`, migrating it if needed.
    pub fn open(app_dir: PathBuf) -> rusqlite::Result<Self> {
        let conn = db::open(&app_dir.join("index.db"))?;
        let cfg = config::load_from(&app_dir);
        Ok(Self {
            db: Mutex::new(conn),
            app_dir,
            views: RwLock::new(None),
            pruned: Mutex::new([None, None]),
            dupes: Mutex::new(None),
            indexing: Arc::default(),
            extracting: Arc::default(),
            cancel_index: Arc::default(),
            cancel_extract: Arc::default(),
            thumbs: OnceLock::new(),
            shown: cfg.shown,
            config_warning: cfg.warning,
            check_for_updates: cfg.check_for_updates,
            update: Mutex::new(None),
            cancel_update: AtomicBool::new(false),
        })
    }

    pub fn db_path(&self) -> PathBuf {
        self.app_dir.join("index.db")
    }

    /// The cached views, built from the DB if there are none yet.
    pub fn views(&self) -> Result<Arc<Views>, String> {
        if let Some(v) = self.views.read().map_err(|e| e.to_string())?.as_ref() {
            return Ok(v.clone());
        }
        let mut slot = self.views.write().map_err(|e| e.to_string())?;
        if let Some(v) = slot.as_ref() {
            return Ok(v.clone());
        }
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        let v = Arc::new(build_views(&conn).map_err(|e| e.to_string())?);
        *slot = Some(v.clone());
        Ok(v)
    }

    pub fn set_views(&self, v: Views) {
        let mut slot = self.views.write().unwrap_or_else(|e| e.into_inner());
        *slot = Some(Arc::new(v));
    }

    /// How a command treats hidden items: `show` is the Show hidden toggle. The counts without
    /// hidden subtrees are computed once per view and set of hidden keys.
    pub fn hide(&self, views: &Arc<Views>, view: View, user: &UserTags, show: bool) -> Hide {
        let items = user.hidden_items();
        if show || items.is_empty() {
            return Hide { items, show, counts: None };
        }
        let (slot, print) = (view as usize, items.fingerprint());
        let mut cache = self.pruned.lock().unwrap_or_else(|e| e.into_inner());
        let counts = match &cache[slot] {
            Some((w, p, c)) if *p == print && w.ptr_eq(&Arc::downgrade(views)) => c.clone(),
            _ => {
                let c = Arc::new(counts_visible(&views.get(view).tree, &items));
                cache[slot] = Some((Arc::downgrade(views), print, c.clone()));
                c
            }
        };
        Hide { items, show, counts: Some(counts) }
    }

    /// The duplicate groups of the current index, read from the DB the first time after the
    /// views changed.
    pub fn dupes(&self, views: &Arc<Views>) -> Result<Arc<Dupes>, String> {
        let mut cache = self.dupes.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((w, d)) = cache.as_ref() {
            if w.ptr_eq(&Arc::downgrade(views)) {
                return Ok(d.clone());
            }
        }
        let archives = {
            let conn = self.db.lock().map_err(|e| e.to_string())?;
            stl_index::dupes::load(&conn).map_err(|e| e.to_string())?
        };
        let sets = group(&archives);
        let by_key = archives.iter().enumerate().map(|(i, a)| (a.key.clone(), i)).collect();
        let d = Arc::new(Dupes { archives, sets, by_key });
        *cache = Some((Arc::downgrade(views), d.clone()));
        Ok(d)
    }

    /// Claim the index run, or `None` if one is already running.
    pub fn try_begin_index(&self) -> Option<IndexGuard> {
        self.indexing.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok()?;
        self.cancel_index.store(false, Ordering::SeqCst);
        Some(IndexGuard(self.indexing.clone()))
    }

    /// Claim the extraction, or `None` if one is already running.
    pub fn try_begin_extract(&self) -> Option<IndexGuard> {
        self.extracting.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok()?;
        self.cancel_extract.store(false, Ordering::SeqCst);
        Some(IndexGuard(self.extracting.clone()))
    }

    pub fn is_indexing(&self) -> bool {
        self.indexing.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_index_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(dir.path().to_path_buf()).unwrap();
        let g = state.try_begin_index().unwrap();
        assert!(state.is_indexing());
        assert!(state.try_begin_index().is_none());
        drop(g);
        assert!(!state.is_indexing());
    }

    #[test]
    fn a_new_run_clears_an_old_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(dir.path().to_path_buf()).unwrap();
        let g = state.try_begin_index().unwrap();
        state.cancel_index.store(true, Ordering::SeqCst);
        // a refused claim leaves the running one's cancel alone
        assert!(state.try_begin_index().is_none());
        assert!(state.cancel_index.load(Ordering::SeqCst));
        drop(g);
        let _g = state.try_begin_index().unwrap();
        assert!(!state.cancel_index.load(Ordering::SeqCst));
        state.cancel_extract.store(true, Ordering::SeqCst);
        let _e = state.try_begin_extract().unwrap();
        assert!(!state.cancel_extract.load(Ordering::SeqCst));
    }

    #[test]
    fn busy_flag_released_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(dir.path().to_path_buf()).unwrap();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = state.try_begin_index().unwrap();
            panic!("boom");
        }));
        assert!(!state.is_indexing());
        assert!(state.try_begin_index().is_some());
    }
}
