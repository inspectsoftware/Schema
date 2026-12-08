use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use crate::index::{Index, NO_PARENT, ORIGINAL};

const MAGIC: &[u8; 8] = b"SCHMIDX2";

pub fn default_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Schema")
        .join("index.bin")
}

pub fn save(index: &Index, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("partial");
    let mut out = BufWriter::with_capacity(1 << 20, File::create(&partial)?);
    out.write_all(MAGIC)?;
    out.write_all(&(index.parent.len() as u64).to_le_bytes())?;
    index.parent.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()))?;
    index.ends.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()))?;
    index.size.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()))?;
    index.mtime.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()))?;
    out.write_all(&index.flags)?;
    out.write_all(&(index.lower.len() as u64).to_le_bytes())?;
    out.write_all(&index.lower)?;
    index.upper.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()))?;
    out.write_all(&(index.originals.len() as u64).to_le_bytes())?;
    for (id, name) in &index.originals {
        out.write_all(&id.to_le_bytes())?;
        out.write_all(&(name.len() as u64).to_le_bytes())?;
        out.write_all(name.as_bytes())?;
    }
    out.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()?;
    fs::rename(partial, path)
}

pub fn load(path: &Path) -> io::Result<Index> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len() as usize;
    let mut r = BufReader::with_capacity(1 << 20, file);
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid("not a Schema index"));
    }
    let fits = |count: usize, width: usize| count.checked_mul(width).is_some_and(|n| n <= file_len);
    let count = read_u64(&mut r)? as usize;
    if !fits(count, 21) {
        return Err(invalid("truncated index"));
    }
    let mut index = Index {
        parent: read_vec(&mut r, count, u32::from_le_bytes)?,
        ends: read_vec(&mut r, count, u32::from_le_bytes)?,
        size: read_vec(&mut r, count, u64::from_le_bytes)?,
        mtime: read_vec(&mut r, count, u32::from_le_bytes)?,
        flags: read_bytes(&mut r, count)?,
        ..Index::default()
    };
    let bytes = read_u64(&mut r)? as usize;
    if !fits(bytes, 1) {
        return Err(invalid("truncated index"));
    }
    index.lower = read_bytes(&mut r, bytes)?;
    index.upper = read_vec(&mut r, bytes.div_ceil(64), u64::from_le_bytes)?;
    for _ in 0..read_u64(&mut r)? {
        let id = read_vec(&mut r, 1, u32::from_le_bytes)?[0];
        let len = read_u64(&mut r)? as usize;
        if !fits(len, 1) {
            return Err(invalid("truncated index"));
        }
        let name = String::from_utf8(read_bytes(&mut r, len)?).map_err(|_| invalid("index names are not UTF-8"))?;
        index.originals.insert(id, name.into());
    }

    let ends_valid = index.ends.windows(2).all(|w| w[0] < w[1])
        && index.ends.last().is_none_or(|&end| end as usize + 1 == index.lower.len())
        && index.ends.iter().all(|&end| index.lower[end as usize] == 0);
    let parents_valid = index.parent.iter().all(|&p| p == NO_PARENT || (p as usize) < count);
    let originals_valid = index.originals.keys().all(|&id| (id as usize) < count && index.flags[id as usize] & ORIGINAL != 0);
    if !(ends_valid && parents_valid && originals_valid && std::str::from_utf8(&index.lower).is_ok()) {
        return Err(invalid("corrupt index"));
    }
    index.finish_load();
    Ok(index)
}

fn read_u64(r: &mut impl Read) -> io::Result<u64> {
    Ok(read_vec(r, 1, u64::from_le_bytes)?[0])
}

fn read_bytes(r: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0u8; len];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_vec<T, const N: usize>(r: &mut impl Read, count: usize, decode: fn([u8; N]) -> T) -> io::Result<Vec<T>> {
    let mut out = Vec::with_capacity(count);
    let mut item = [0u8; N];
    for _ in 0..count {
        r.read_exact(&mut item)?;
        out.push(decode(item));
    }
    Ok(out)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
