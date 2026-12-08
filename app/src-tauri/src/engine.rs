use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use schema_core::{RecommendedWatcher, SharedIndex, fixed_drives, refresh, store, watch};

pub struct Engine {
    pub index: SharedIndex,
    indexing: Arc<AtomicBool>,
    _watcher: Mutex<Option<RecommendedWatcher>>,
}

impl Engine {
    pub fn start() -> Self {
        let file = store::default_path();
        let roots = fixed_drives();
        let index: SharedIndex = Arc::new(store::load(&file).unwrap_or_default().into());
        let watcher = watch::watch(index.clone(), &roots).ok();
        let indexing = Arc::new(AtomicBool::new(true));
        let (shared, busy) = (index.clone(), indexing.clone());
        thread::spawn(move || {
            refresh(&shared, &roots);
            busy.store(false, Ordering::Relaxed);
            let _ = store::save(&shared.read(), &file);
        });
        Engine { index, indexing, _watcher: Mutex::new(watcher) }
    }

    pub fn is_indexing(&self) -> bool {
        self.indexing.load(Ordering::Relaxed)
    }
}
