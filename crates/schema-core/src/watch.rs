use std::path::PathBuf;

use notify::event::{EventKind, ModifyKind, RenameMode};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::{Index, SharedIndex, refresh_tree};

pub fn watch(index: SharedIndex, roots: &[PathBuf]) -> notify::Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if let Ok(event) = event {
            let new_dirs = apply(&mut index.write(), event);
            new_dirs.into_iter().for_each(|dir| refresh_tree(&index, dir));
        }
    })?;
    for root in roots {
        let _ = watcher.watch(root, RecursiveMode::Recursive);
    }
    Ok(watcher)
}

fn apply(index: &mut Index, event: Event) -> Vec<PathBuf> {
    let paths: Vec<String> = event.paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    match event.kind {
        EventKind::Access(_) => Vec::new(),
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            paths.iter().for_each(|p| index.remove(p));
            Vec::new()
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if paths.len() == 2 => {
            index.rename(&paths[0], &paths[1]).into_iter().collect()
        }
        _ => paths.iter().filter_map(|p| index.upsert(p)).collect(),
    }
}
