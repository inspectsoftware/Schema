use std::borrow::Cow;
use std::cmp::Reverse;
use std::cell::RefCell;
use std::collections::{BinaryHeap, HashMap};
use std::fs::Metadata;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::time::UNIX_EPOCH;

use memchr::memmem::Finder;
use memchr::memrchr;
use rayon::prelude::*;

use crate::SharedIndex;
use crate::list::Listing;
use crate::query::{Query, Range, is_program};

pub(crate) const NO_PARENT: u32 = u32::MAX;
pub(crate) const DIR: u8 = 1;
pub(crate) const DELETED: u8 = 2;
pub(crate) const ORIGINAL: u8 = 4;
const SEPARATORS: [char; 2] = ['\\', '/'];
const TERMINATOR: u8 = 0;
const CHUNK: usize = 1 << 15;
const NO_EXT: u16 = 0;
const RARE_EXT: u16 = u16::MAX;

#[derive(Default)]
pub struct Index {
    pub(crate) parent: Vec<u32>,
    pub(crate) ends: Vec<u32>,
    pub(crate) size: Vec<u64>,
    pub(crate) mtime: Vec<u32>,
    pub(crate) flags: Vec<u8>,
    pub(crate) lower: Vec<u8>,
    pub(crate) upper: Vec<u64>,
    pub(crate) originals: HashMap<u32, Box<str>>,
    pub(crate) ext: Vec<u16>,
    pub(crate) ext_names: Vec<Box<[u8]>>,
    pub(crate) ext_ids: HashMap<Box<[u8]>, u16>,
    pub(crate) live: usize,
    pub(crate) roots: Vec<u32>,
    pub(crate) children: Children,
}

pub struct Results {
    pub total: usize,
    pub ids: Vec<u32>,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

#[derive(Default)]
pub(crate) struct Children {
    start: Vec<u32>,
    list: Vec<u32>,
    added: HashMap<u32, Vec<u32>>,
}

impl Children {
    fn build(parents: &[u32]) -> Self {
        let mut start = vec![0u32; parents.len() + 1];
        for &p in parents.iter().filter(|&&p| p != NO_PARENT) {
            start[p as usize + 1] += 1;
        }
        for i in 0..parents.len() {
            start[i + 1] += start[i];
        }
        let mut next = start.clone();
        let mut list = vec![0u32; start[parents.len()] as usize];
        for (id, &p) in parents.iter().enumerate().filter(|(_, p)| **p != NO_PARENT) {
            let slot = &mut next[p as usize];
            list[*slot as usize] = id as u32;
            *slot += 1;
        }
        Children { start, list, added: HashMap::new() }
    }

    fn of(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let built = match (self.start.get(id as usize), self.start.get(id as usize + 1)) {
            (Some(&from), Some(&to)) => &self.list[from as usize..to as usize],
            _ => &[],
        };
        built.iter().chain(self.added.get(&id).into_iter().flatten()).copied()
    }
}

fn stats(md: &Metadata) -> (u64, u32) {
    let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    (if md.is_dir() { 0 } else { md.len() }, mtime.map_or(0, |d| d.as_secs().min(u32::MAX as u64) as u32))
}

fn reserve_more<T>(items: &mut Vec<T>, needed: usize) {
    if items.capacity() - items.len() < needed {
        items.reserve_exact((items.capacity() / 8).max(needed + 4096));
    }
}

thread_local! {
    static LISTING: RefCell<Listing> = RefCell::new(Listing::default());
}

fn root_name(root: &Path) -> String {
    let mut name = root.to_string_lossy().into_owned();
    if !name.ends_with(SEPARATORS) {
        name.push(MAIN_SEPARATOR);
    }
    name
}

struct Top {
    total: usize,
    limit: usize,
    best: BinaryHeap<Reverse<(i32, Reverse<u32>)>>,
}

impl Top {
    fn new(limit: usize) -> Self {
        Top { total: 0, limit, best: BinaryHeap::with_capacity(limit + 1) }
    }

    fn push(&mut self, score: i32, id: u32) {
        self.total += 1;
        if self.best.len() < self.limit {
            self.best.push(Reverse((score, Reverse(id))));
        } else if self.best.peek().is_some_and(|worst| (score, Reverse(id)) > worst.0) {
            self.best.pop();
            self.best.push(Reverse((score, Reverse(id))));
        }
    }

    fn merge(mut self, other: Top) -> Top {
        self.total += other.total;
        for Reverse((score, Reverse(id))) in other.best {
            self.push(score, id);
            self.total -= 1;
        }
        self
    }
}

struct Within {
    ancestors: Vec<Vec<u64>>,
    paths: Vec<String>,
}

fn has_bit(bits: &[u64], i: usize) -> bool {
    bits.get(i / 64).is_some_and(|word| word & (1 << (i % 64)) != 0)
}

fn put_bit(bits: &mut [u64], i: usize, on: bool) {
    let mask = 1 << (i % 64);
    if on {
        bits[i / 64] |= mask;
    } else {
        bits[i / 64] &= !mask;
    }
}

impl Index {
    pub fn scan(roots: &[PathBuf]) -> Index {
        let shared = SharedIndex::default();
        refresh(&shared, roots);
        std::sync::Arc::try_unwrap(shared).map(|lock| lock.into_inner()).unwrap_or_default()
    }

    pub(crate) fn finish_load(&mut self) {
        self.live = self.flags.iter().filter(|&&f| f & DELETED == 0).count();
        self.ext = (0..self.parent.len() as u32).map(|id| self.ext_id(id)).collect();
        self.rebuild_links();
    }

    fn ext_bytes(&self, id: u32) -> &[u8] {
        let name = self.lower_bytes(id);
        match memrchr(b'.', name) {
            Some(dot) if self.flags[id as usize] & DIR == 0 => &name[dot + 1..],
            _ => &[],
        }
    }

    fn ext_id(&mut self, id: u32) -> u16 {
        let ext = self.ext_bytes(id);
        if ext.is_empty() {
            return NO_EXT;
        }
        if let Some(&known) = self.ext_ids.get(ext) {
            return known;
        }
        let ext: Box<[u8]> = ext.into();
        if self.ext_names.is_empty() {
            self.ext_names.push(Box::default());
        }
        if self.ext_names.len() >= RARE_EXT as usize {
            return RARE_EXT;
        }
        let fresh = self.ext_names.len() as u16;
        self.ext_names.push(ext.clone());
        self.ext_ids.insert(ext, fresh);
        fresh
    }

    fn ext_filter(&self, query: &Query) -> Option<Vec<bool>> {
        if query.exts.is_empty() {
            return None;
        }
        let mut allowed = vec![false; self.ext_names.len().max(1)];
        for ext in &query.exts {
            if let Some(&id) = self.ext_ids.get(ext.as_bytes()) {
                allowed[id as usize] = true;
            }
        }
        Some(allowed)
    }

    fn rebuild_links(&mut self) {
        self.roots = (0..self.parent.len() as u32).filter(|&id| self.parent[id as usize] == NO_PARENT).collect();
        self.children = Children::build(&self.parent);
    }

    fn push(&mut self, parent: u32, name: &str, is_dir: bool, size: u64, mtime: u32) -> u32 {
        let id = self.parent.len() as u32;
        let from = self.lower.len();
        let mut flags = if is_dir { DIR } else { 0 };
        reserve_more(&mut self.lower, name.len() * 3 + 1);
        reserve_more(&mut self.upper, 64);
        reserve_more(&mut self.parent, 1);
        reserve_more(&mut self.ends, 1);
        reserve_more(&mut self.size, 1);
        reserve_more(&mut self.mtime, 1);
        reserve_more(&mut self.flags, 1);
        reserve_more(&mut self.ext, 1);
        if name.is_ascii() {
            self.lower.extend(name.bytes().map(|b| b.to_ascii_lowercase()));
        } else {
            let lower = name.to_lowercase();
            if lower != name {
                flags |= ORIGINAL;
                self.originals.insert(id, name.into());
            }
            self.lower.extend_from_slice(lower.as_bytes());
        }
        self.ends.push(self.lower.len() as u32);
        self.lower.push(TERMINATOR);
        self.upper.resize(self.lower.len().div_ceil(64), 0);
        if flags & ORIGINAL == 0 {
            for (i, b) in name.bytes().enumerate().filter(|(_, b)| b.is_ascii_uppercase()) {
                put_bit(&mut self.upper, from + i, b.is_ascii_uppercase());
            }
        }
        self.parent.push(parent);
        self.size.push(size);
        self.mtime.push(mtime);
        self.flags.push(flags);
        let ext = self.ext_id(id);
        self.ext.push(ext);
        self.live += 1;
        id
    }

    fn span(&self, id: u32) -> (usize, usize) {
        let from = if id == 0 { 0 } else { self.ends[id as usize - 1] as usize + 1 };
        (from, self.ends[id as usize] as usize)
    }

    fn lower_bytes(&self, id: u32) -> &[u8] {
        let (from, to) = self.span(id);
        &self.lower[from..to]
    }

    fn lower_str(&self, id: u32) -> &str {
        std::str::from_utf8(self.lower_bytes(id)).unwrap_or_default()
    }

    pub fn name(&self, id: u32) -> Cow<'_, str> {
        if self.flags[id as usize] & ORIGINAL != 0
            && let Some(original) = self.originals.get(&id)
        {
            return Cow::Borrowed(original);
        }
        let (from, to) = self.span(id);
        let lower = self.lower_str(id);
        if !(from..to).any(|i| has_bit(&self.upper, i)) {
            return Cow::Borrowed(lower);
        }
        let restored = lower.bytes().enumerate().map(|(i, b)| if has_bit(&self.upper, from + i) { b.to_ascii_uppercase() } else { b });
        Cow::Owned(String::from_utf8(restored.collect()).unwrap_or_default())
    }

    fn same_name(&self, id: u32, name: &str) -> bool {
        if self.flags[id as usize] & ORIGINAL != 0 {
            return self.originals.get(&id).is_some_and(|original| **original == *name);
        }
        let (from, to) = self.span(id);
        to - from == name.len()
            && name.bytes().enumerate().all(|(i, b)| {
                self.lower[from + i] == b.to_ascii_lowercase() && has_bit(&self.upper, from + i) == b.is_ascii_uppercase()
            })
    }

    pub fn is_dir(&self, id: u32) -> bool {
        self.flags[id as usize] & DIR != 0
    }

    pub fn size(&self, id: u32) -> u64 {
        self.size[id as usize]
    }

    pub fn modified(&self, id: u32) -> i64 {
        self.mtime[id as usize] as i64
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub fn path(&self, id: u32) -> String {
        let mut chain = Vec::new();
        let mut current = id;
        while current != NO_PARENT {
            chain.push(current);
            current = self.parent[current as usize];
        }
        let mut path = String::new();
        for (depth, &id) in chain.iter().rev().enumerate() {
            if depth > 1 {
                path.push(MAIN_SEPARATOR);
            }
            path.push_str(&self.name(id));
        }
        path
    }

    fn live_children(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.children.of(id).filter(move |&c| self.parent[c as usize] == id && self.flags[c as usize] & DELETED == 0)
    }

    pub fn find(&self, path: &str) -> Option<u32> {
        let lower = path.to_lowercase();
        self.roots.iter().find_map(|&root| {
            let rest = lower.strip_prefix(self.lower_str(root).trim_end_matches(SEPARATORS))?;
            if !(rest.is_empty() || rest.starts_with(SEPARATORS)) || self.flags[root as usize] & DELETED != 0 {
                return None;
            }
            rest.split(SEPARATORS)
                .filter(|part| !part.is_empty())
                .try_fold(root, |dir, part| self.live_children(dir).find(|&c| self.lower_bytes(c) == part.as_bytes()))
        })
    }

    pub fn search(&self, query: &Query, limit: usize) -> Results {
        if query.is_empty() || limit == 0 {
            return Results { total: 0, ids: Vec::new() };
        }
        let finders: Vec<Finder> = query.terms.iter().map(|t| Finder::new(t.as_bytes())).collect();
        let anchor = match (query.terms.iter().max_by_key(|t| t.len()), query.exts.as_slice()) {
            (Some(term), _) => Some(term.as_bytes().to_vec()),
            (None, [ext]) => Some(format!(".{ext}\0").into_bytes()),
            _ => None,
        };
        let anchor = anchor.as_deref().map(Finder::new);
        let within = self.within(query);
        let exts = self.ext_filter(query);
        let count = self.parent.len();
        let top = (0..count.div_ceil(CHUNK))
            .into_par_iter()
            .map(|chunk| {
                let ids = chunk * CHUNK..count.min((chunk + 1) * CHUNK);
                let mut top = Top::new(limit);
                let mut visit = |id: u32| {
                    if let Some(score) = self.score(id, query, exts.as_deref(), &finders)
                        && self.passes(&within, id)
                    {
                        top.push(score, id);
                    }
                };
                match &anchor {
                    Some(finder) => self.scan_chunk(ids, finder, &mut visit),
                    None => ids.for_each(|id| visit(id as u32)),
                }
                top
            })
            .reduce(|| Top::new(limit), Top::merge);
        let mut best = top.best.into_vec();
        best.sort_unstable();
        Results { total: top.total, ids: best.into_iter().map(|Reverse((_, Reverse(id)))| id).collect() }
    }

    fn scan_chunk(&self, ids: std::ops::Range<usize>, finder: &Finder, visit: &mut impl FnMut(u32)) {
        if ids.is_empty() {
            return;
        }
        let base = self.span(ids.start as u32).0;
        let haystack = &self.lower[base..=self.ends[ids.end - 1] as usize];
        let mut id = ids.start;
        let mut at = 0;
        while let Some(found) = finder.find(&haystack[at..]) {
            let position = base + at + found;
            while (self.ends[id] as usize) < position {
                id += 1;
            }
            visit(id as u32);
            at = self.ends[id] as usize + 1 - base;
            if at >= haystack.len() {
                break;
            }
        }
    }

    fn score(&self, id: u32, query: &Query, exts: Option<&[bool]>, finders: &[Finder]) -> Option<i32> {
        let i = id as usize;
        let ext_allowed = |allowed: &[bool]| match self.ext[i] {
            RARE_EXT => query.exts.iter().any(|x| x.as_bytes() == self.ext_bytes(id)),
            known => allowed.get(known as usize).copied().unwrap_or(false),
        };
        if exts.is_some_and(|allowed| !ext_allowed(allowed)) {
            return None;
        }
        let flags = self.flags[i];
        let is_dir = flags & DIR != 0;
        if flags & DELETED != 0 || self.parent[i] == NO_PARENT || query.dirs.is_some_and(|want| want != is_dir) {
            return None;
        }
        if query.size != Range::default() && !query.size.contains(self.size[i] as i64) {
            return None;
        }
        if query.modified != Range::default() && !query.modified.contains(self.mtime[i] as i64) {
            return None;
        }
        let name = self.lower_bytes(id);
        let ext = self.ext_bytes(id);
        let mut score = 0;
        for finder in finders {
            score += match finder.find(name)? {
                0 => 300,
                at if !name[at - 1].is_ascii_alphanumeric() => 150,
                _ => 50,
            };
        }
        let stem = if ext.is_empty() { name } else { &name[..name.len() - ext.len() - 1] };
        if !query.phrase.is_empty() && (stem == query.phrase.as_bytes() || name == query.phrase.as_bytes()) {
            score += 1000;
        }
        if is_program(ext) {
            score += 200;
        }
        Some(score - name.len().min(200) as i32)
    }

    fn within(&self, query: &Query) -> Within {
        let (paths, names): (Vec<&String>, Vec<&String>) = query.within.iter().partition(|w| w.contains(SEPARATORS));
        let ancestors = names
            .into_iter()
            .map(|name| {
                let finder = Finder::new(name.as_bytes());
                let count = self.parent.len();
                let hits: Vec<Vec<u32>> = (0..count.div_ceil(CHUNK))
                    .into_par_iter()
                    .map(|chunk| {
                        let mut hits = Vec::new();
                        self.scan_chunk(chunk * CHUNK..count.min((chunk + 1) * CHUNK), &finder, &mut |id| hits.push(id));
                        hits
                    })
                    .collect();
                let mut bits = vec![0u64; count.div_ceil(64)];
                hits.iter().flatten().for_each(|&id| put_bit(&mut bits, id as usize, true));
                bits
            })
            .collect();
        Within { ancestors, paths: paths.into_iter().cloned().collect() }
    }

    fn passes(&self, within: &Within, id: u32) -> bool {
        let under = |bits: &Vec<u64>| {
            let mut current = id;
            while current != NO_PARENT {
                if has_bit(bits, current as usize) {
                    return true;
                }
                current = self.parent[current as usize];
            }
            false
        };
        within.ancestors.iter().all(under) && {
            within.paths.is_empty() || {
                let path = self.path(id).to_lowercase();
                within.paths.iter().all(|w| path.contains(w.as_str()))
            }
        }
    }

    pub fn usage(&self, path: &str) -> Option<Usage> {
        let id = self.find(path)?;
        let mut usage = Usage::default();
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if self.is_dir(id) {
                usage.dirs += 1;
                stack.extend(self.live_children(id));
            } else {
                usage.files += 1;
                usage.bytes += self.size(id);
            }
        }
        if self.is_dir(id) {
            usage.dirs -= 1;
        }
        Some(usage)
    }

    fn add_child(&mut self, parent: u32, name: &str, is_dir: bool, size: u64, mtime: u32) -> u32 {
        let id = self.push(parent, name, is_dir, size, mtime);
        self.children.added.entry(parent).or_default().push(id);
        id
    }


    fn delete_tree(&mut self, id: u32) {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if self.flags[id as usize] & DELETED == 0 {
                stack.extend(self.live_children(id));
                self.flags[id as usize] |= DELETED;
                self.live -= 1;
            }
        }
    }

    fn relink(&mut self, id: u32, parent: u32, name: &str) -> u32 {
        let i = id as usize;
        let fresh = self.add_child(parent, name, self.flags[i] & DIR != 0, self.size[i], self.mtime[i]);
        let moved: Vec<u32> = self.live_children(id).collect();
        for &child in &moved {
            self.parent[child as usize] = fresh;
        }
        self.children.added.entry(fresh).or_default().extend(moved);
        self.flags[i] |= DELETED;
        self.live -= 1;
        fresh
    }

    /// Records the current state of `path`. Returns the path again when it is a directory that was
    /// just added, whose contents still have to be listed with [`refresh_tree`].
    pub fn upsert(&mut self, path: &str) -> Option<PathBuf> {
        let Ok(md) = std::fs::symlink_metadata(path) else {
            self.remove(path);
            return None;
        };
        let (size, mtime) = stats(&md);
        if let Some(id) = self.find(path) {
            self.size[id as usize] = size;
            self.mtime[id as usize] = mtime;
            return None;
        }
        let file = Path::new(path);
        let (parent, name) = (file.parent()?, file.file_name()?);
        let pid = self.find(&parent.to_string_lossy())?;
        self.add_child(pid, &name.to_string_lossy(), md.is_dir(), size, mtime);
        (md.is_dir() && !md.is_symlink()).then(|| file.to_path_buf())
    }

    pub fn remove(&mut self, path: &str) {
        if let Some(id) = self.find(path) {
            self.delete_tree(id);
        }
    }

    /// Moves `from` to `to`, or records `to` like [`Index::upsert`] when `from` is not indexed.
    pub fn rename(&mut self, from: &str, to: &str) -> Option<PathBuf> {
        let Some(id) = self.find(from) else { return self.upsert(to) };
        if let Some(existing) = self.find(to).filter(|&existing| existing != id) {
            self.delete_tree(existing);
        }
        let target = Path::new(to);
        let (parent, name) = (target.parent()?, target.file_name()?);
        let Some(pid) = self.find(&parent.to_string_lossy()) else {
            self.remove(from);
            return None;
        };
        self.relink(id, pid, &name.to_string_lossy());
        None
    }

    fn sync_dir(&mut self, id: u32, listing: &Listing) -> Vec<(usize, u32)> {
        let disk = &listing.items;
        let mut known: Vec<u32> = self.live_children(id).collect();
        known.sort_unstable_by(|&a, &b| self.lower_bytes(a).cmp(self.lower_bytes(b)));
        let mut descend = Vec::new();
        let (mut d, mut k) = (0, 0);
        while d < disk.len() || k < known.len() {
            let order = match (disk.get(d), known.get(k)) {
                (Some(c), Some(&old)) => listing.lower(c).cmp(self.lower_bytes(old)),
                (Some(_), None) => std::cmp::Ordering::Less,
                _ => std::cmp::Ordering::Greater,
            };
            match order {
                std::cmp::Ordering::Greater => {
                    self.delete_tree(known[k]);
                    k += 1;
                    continue;
                }
                std::cmp::Ordering::Less => {
                    let c = &disk[d];
                    let new = self.add_child(id, listing.name(c), c.is_dir, c.size, c.mtime);
                    if c.is_dir {
                        descend.push((d, new));
                    }
                }
                std::cmp::Ordering::Equal => {
                    let (c, mut old) = (&disk[d], known[k]);
                    k += 1;
                    let name = listing.name(c);
                    if self.is_dir(old) != c.is_dir {
                        self.delete_tree(old);
                        old = self.add_child(id, name, c.is_dir, c.size, c.mtime);
                    } else if !self.same_name(old, name) {
                        old = self.relink(old, id, name);
                    }
                    self.size[old as usize] = c.size;
                    self.mtime[old as usize] = c.mtime;
                    if c.is_dir {
                        descend.push((d, old));
                    }
                }
            }
            d += 1;
        }
        descend
    }

    fn compact(&mut self) {
        let count = self.parent.len();
        let mut remap = vec![NO_PARENT; count];
        let mut kept = 0u32;
        for id in 0..count {
            if self.flags[id] & DELETED == 0 {
                remap[id] = kept;
                kept += 1;
            }
        }
        if kept as usize != count {
            let originals = std::mem::take(&mut self.originals);
            let (mut write, mut byte, mut read_from) = (0usize, 0usize, 0usize);
            for read in 0..count {
                let end = self.ends[read] as usize;
                if self.flags[read] & DELETED == 0 {
                    let len = end - read_from;
                    self.lower.copy_within(read_from..=end, byte);
                    for offset in 0..=len {
                        let upper = has_bit(&self.upper, read_from + offset);
                        put_bit(&mut self.upper, byte + offset, upper);
                    }
                    let parent = self.parent[read];
                    self.parent[write] = if parent == NO_PARENT { NO_PARENT } else { remap[parent as usize] };
                    self.ends[write] = (byte + len) as u32;
                    self.size[write] = self.size[read];
                    self.mtime[write] = self.mtime[read];
                    self.flags[write] = self.flags[read];
                    self.ext[write] = self.ext[read];
                    if let Some(original) = originals.get(&(read as u32)) {
                        self.originals.insert(write as u32, original.clone());
                    }
                    byte += len + 1;
                    write += 1;
                }
                read_from = end + 1;
            }
            self.parent.truncate(write);
            self.ends.truncate(write);
            self.size.truncate(write);
            self.mtime.truncate(write);
            self.flags.truncate(write);
            self.ext.truncate(write);
            self.lower.truncate(byte);
            self.upper.truncate(byte.div_ceil(64));
            if let Some(last) = self.upper.last_mut().filter(|_| byte % 64 != 0) {
                *last &= (1 << (byte % 64)) - 1;
            }
        }
        self.live = kept as usize;
        self.rebuild_links();
        self.parent.shrink_to_fit();
        self.ends.shrink_to_fit();
        self.size.shrink_to_fit();
        self.mtime.shrink_to_fit();
        self.flags.shrink_to_fit();
        self.ext.shrink_to_fit();
        self.lower.shrink_to_fit();
        self.upper.shrink_to_fit();
    }
}

pub fn refresh(shared: &SharedIndex, roots: &[PathBuf]) {
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 8));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("schema-refresh-{i}"))
        .start_handler(|_| crate::priority::background(true))
        .build()
        .expect("failed to start refresh threads");
    pool.scope(|scope| {
        for root in roots {
            let name = root_name(root);
            let id = crate::priority::foreground(|| {
                let mut index = shared.write();
                let existing = index.roots.iter().copied().find(|&r| index.lower_bytes(r) == name.to_lowercase().as_bytes());
                existing.unwrap_or_else(|| {
                    let id = index.push(NO_PARENT, &name, true, 0, 0);
                    index.roots.push(id);
                    id
                })
            });
            scope.spawn(move |scope| refresh_dir(scope, shared, root.clone(), id));
        }
    });
    shared.write().compact();
}

/// Lists `dir` and everything below it into the index, holding the write lock for one directory at a time.
pub fn refresh_tree(shared: &SharedIndex, dir: PathBuf) {
    let mut listing = Listing::default();
    let mut pending = vec![dir];
    while let Some(dir) = pending.pop() {
        listing.read(&dir);
        let mut index = shared.write();
        let Some(id) = index.find(&dir.to_string_lossy()) else { continue };
        let found = index.sync_dir(id, &listing);
        pending.extend(found.into_iter().map(|(item, _)| dir.join(listing.name(&listing.items[item]))));
    }
}

fn refresh_dir<'s>(scope: &rayon::Scope<'s>, shared: &'s SharedIndex, dir: PathBuf, id: u32) {
    let descend: Vec<(PathBuf, u32)> = LISTING.with_borrow_mut(|listing| {
        listing.read(&dir);
        let found = crate::priority::foreground(|| {
            let mut index = shared.write();
            if index.flags[id as usize] & DELETED != 0 { Vec::new() } else { index.sync_dir(id, listing) }
        });
        found.into_iter().map(|(item, child)| (dir.join(listing.name(&listing.items[item])), child)).collect()
    });
    for (path, child) in descend {
        scope.spawn(move |scope| refresh_dir(scope, shared, path, child));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree() -> PathBuf {
        let root = std::env::temp_dir().join(format!("schema-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("docs").join("sub")).unwrap();
        fs::write(root.join("Alpha Report.pdf"), b"0123456789").unwrap();
        fs::write(root.join("alpha.exe"), b"").unwrap();
        fs::write(root.join("Ärger Ünïcode.TXT"), b"").unwrap();
        fs::write(root.join("docs").join("notes.txt"), b"abc").unwrap();
        fs::write(root.join("docs").join("sub").join("deep.txt"), b"abcd").unwrap();
        root
    }

    fn names(index: &Index, query: &str) -> Vec<String> {
        index.search(&Query::parse(query), 50).ids.iter().map(|&id| index.name(id).into_owned()).collect()
    }

    fn s(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn scans_searches_and_tracks_changes() {
        let root = tree();
        let shared = SharedIndex::default();
        refresh(&shared, std::slice::from_ref(&root));
        let mut index = shared.write();

        assert_eq!(names(&index, "ALPHA"), ["alpha.exe", "Alpha Report.pdf"]);
        assert_eq!(names(&index, "ext:pdf"), ["Alpha Report.pdf"]);
        assert_eq!(names(&index, "*.txt"), ["deep.txt", "notes.txt", "Ärger Ünïcode.TXT"]);
        assert_eq!(names(&index, "ärger"), ["Ärger Ünïcode.TXT"]);
        assert_eq!(names(&index, "type:folder"), ["sub", "docs"]);
        assert_eq!(names(&index, "deep in:sub"), ["deep.txt"]);
        assert_eq!(names(&index, "t in:docs"), ["deep.txt", "notes.txt"]);
        assert_eq!(names(&index, "size:>5 report"), ["Alpha Report.pdf"]);
        assert!(names(&index, "size:>5 notes").is_empty());
        assert_eq!(index.search(&Query::parse("t"), 2).total, 4);

        let deep = index.search(&Query::parse("deep"), 1).ids[0];
        assert_eq!(index.path(deep), s(&root.join("docs").join("sub").join("deep.txt")));
        assert_eq!(index.find(&s(&root.join("DOCS").join("Sub"))), index.find(&s(&root.join("docs").join("sub"))));
        assert_eq!(index.usage(&s(&root.join("docs"))), Some(Usage { bytes: 7, files: 2, dirs: 1 }));

        fs::create_dir_all(root.join("new").join("inner")).unwrap();
        fs::write(root.join("new").join("fresh.txt"), b"").unwrap();
        assert_eq!(index.upsert(&s(&root.join("new").join("fresh.txt"))), None);
        let new = index.upsert(&s(&root.join("new"))).unwrap();
        drop(index);
        refresh_tree(&shared, new);
        let mut index = shared.write();
        assert_eq!(names(&index, "fresh"), ["fresh.txt"]);
        assert_eq!(names(&index, "inner"), ["inner"]);

        fs::rename(root.join("docs"), root.join("new").join("Moved")).unwrap();
        index.rename(&s(&root.join("docs")), &s(&root.join("new").join("Moved")));
        let deep = index.search(&Query::parse("deep"), 1).ids[0];
        assert_eq!(index.path(deep), s(&root.join("new").join("Moved").join("sub").join("deep.txt")));

        fs::remove_dir_all(root.join("new")).unwrap();
        index.remove(&s(&root.join("new")));
        assert!(names(&index, "deep").is_empty());
        assert!(names(&index, "fresh").is_empty());
        assert!(names(&index, "inner").is_empty());
        assert_eq!(index.len(), 4);

        let file = root.join("index.bin");
        crate::store::save(&index, &file).unwrap();
        let loaded = crate::store::load(&file).unwrap();
        assert_eq!(names(&loaded, "a"), names(&index, "a"));
        assert_eq!(loaded.len(), index.len());
        drop(index);

        fs::write(root.join("docs2.txt"), b"x").unwrap();
        fs::remove_file(root.join("alpha.exe")).unwrap();
        fs::rename(root.join("Alpha Report.pdf"), root.join("ALPHA REPORT.pdf")).unwrap();
        refresh(&shared, std::slice::from_ref(&root));
        let index = shared.read();
        assert_eq!(names(&index, "alpha"), ["ALPHA REPORT.pdf"]);
        assert_eq!(names(&index, "docs2"), ["docs2.txt"]);
        assert_eq!(index.len(), index.parent.len());
        assert_eq!(index.len(), 5);

        fs::remove_dir_all(&root).unwrap();
    }
}
