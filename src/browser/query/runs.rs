//! Sort disk-backed names in bounded batches. Sequential runs avoid one
//! random B-tree insertion per matching path. The row ID breaks basename ties.
use super::{AtomicBool, Indices, Key, Query, Rows, check, message};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::File,
    io::{self, BufReader, BufWriter, Read, Write},
    os::unix::fs::FileExt,
};

// The 4 MiB reservation covers either 2 MiB of names, 96K descriptors
// and a write buffer, or 128 readers of 16 KiB plus their heap heads.
// Each run writes at most DATA + 5 * KEYS bytes to the private file.
const DATA: usize = 2 << 20;
const KEYS: usize = 96 << 10;
const RUNS: usize = 128;
#[derive(Clone, Copy)]
struct Record {
    id: u32,
    start: u32,
    len: u8,
}

impl Record {
    fn key(self, data: &[u8]) -> (&[u8], u32) {
        let start = self.start as usize;
        (&data[start..start + usize::from(self.len)], self.id)
    }
}

// One anonymous file, with an independent read position for each sorted run.
struct Cursor<'a>(&'a File, u64);
impl Read for Cursor<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read_at(buf, self.1)?;
        self.1 += n as u64;
        Ok(n)
    }
}

fn spill(
    out: &mut impl Write,
    keys: &mut [Record],
    data: &[u8],
    stop: &AtomicBool,
) -> Result<(), String> {
    keys.sort_unstable_by_key(|record| record.key(data));
    for record in keys {
        check(stop)?;
        let (name, id) = record.key(data);
        out.write_all(&[record.len])
            .and_then(|()| out.write_all(&id.to_le_bytes()))
            .and_then(|()| out.write_all(name))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn sort(rows: &Rows, q: &Query, stop: &AtomicBool) -> Result<Option<Indices>, String> {
    let _scratch = rows.budget().reserve(4 << 20)?;
    let mut hits = Indices::new(rows.budget());
    let file = crate::operations::temporary_sort_file()?;
    let mut runs = Vec::new();
    {
        let mut keys = Vec::new();
        keys.try_reserve_exact(KEYS).map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        data.try_reserve_exact(DATA).map_err(|e| e.to_string())?;
        let mut out = BufWriter::with_capacity(65536, &file);
        let mut offset = 0;
        if !rows.matching_paths(q, stop, |i, path| {
            let bytes = path.rsplit('/').next().unwrap_or_default().as_bytes();
            let Ok(len) = u8::try_from(bytes.len()) else {
                return Ok(false);
            };
            if keys.len() == KEYS || data.len() + bytes.len() > DATA {
                if runs.len() + 1 == RUNS {
                    return Ok(false);
                }
                spill(&mut out, &mut keys, &data, stop)?;
                let bytes_written = (data.len() + 5 * keys.len()) as u64;
                runs.push((offset, bytes_written, keys.len()));
                offset += bytes_written;
                keys.clear();
                data.clear();
            }
            let id = u32::try_from(i).map_err(|_| message(Key::TreeLimit).to_owned())?;
            let start =
                u32::try_from(data.len()).map_err(|_| message(Key::TreeLimit).to_owned())?;
            keys.push(Record { id, start, len });
            data.extend_from_slice(bytes);
            Ok(true)
        })? {
            return Ok(None);
        }
        if runs.is_empty() {
            keys.sort_unstable_by_key(|record| record.key(&data));
            for record in keys {
                check(stop)?;
                hits.push(record.id as usize)?;
            }
            return Ok(Some(hits));
        }
        spill(&mut out, &mut keys, &data, stop)?;
        runs.push((offset, (data.len() + 5 * keys.len()) as u64, keys.len()));
        out.flush().map_err(|e| e.to_string())?;
    }

    let mut readers: Vec<_> = runs
        .into_iter()
        .map(|(offset, bytes, n)| {
            (
                BufReader::with_capacity(16384, Cursor(&file, offset)).take(bytes),
                n,
            )
        })
        .collect();
    let run_count = readers.len();
    let mut heap = BinaryHeap::with_capacity(run_count);
    // Reuse one name buffer per run, including when its head changes length.
    let mut advance = |i: usize, mut bytes: Vec<u8>| {
        let (reader, left) = &mut readers[i];
        if *left == 0 {
            if reader.limit() != 0 {
                return Err(message(Key::TreeReadFailed).to_owned());
            }
            return Ok::<_, String>(None);
        }
        let mut header = [0; 5];
        reader.read_exact(&mut header).map_err(|e| e.to_string())?;
        let [len, a, b, c, d] = header;
        bytes.resize(usize::from(len), 0);
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        *left -= 1;
        let id = u32::from_le_bytes([a, b, c, d]);
        if id as usize >= rows.outline.len() {
            return Err(message(Key::TreeReadFailed).to_owned());
        }
        Ok(Some(Reverse((bytes, id, i))))
    };
    for i in 0..run_count {
        check(stop)?;
        heap.extend(advance(i, Vec::with_capacity(255))?);
    }
    while let Some(Reverse((bytes, id, i))) = heap.pop() {
        check(stop)?;
        hits.push(id as usize)?;
        heap.extend(advance(i, bytes)?);
    }
    Ok(Some(hits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{Entry, budget::Budget};

    #[test]
    fn runs_merge_variable_length_names_with_preorder_ties_and_return_scratch_space() {
        let budget = Budget::new(12 << 20);
        let mut rows = Rows::with_budget(budget.clone());
        rows.spill_at = 0;
        // More than two runs, with repeated basenames in reverse parent order.
        let names = ["β".repeat(127), "a".repeat(255), "a".repeat(254)];
        let count = 18_000;
        for i in 0..count {
            rows.put(
                i,
                Entry {
                    path: format!("{}/{}", count - i, names[i % 3]).into(),
                    regular: true,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        rows.finish().unwrap();
        let available = budget.remaining();
        let result = sort(&rows, &Query::default(), &false.into())
            .unwrap()
            .unwrap();
        let expected = [2, 1, 0]
            .into_iter()
            .flat_map(|start| (start..count).step_by(3));
        assert!(result.iter().map(|&i| i as usize).eq(expected));
        drop(result);
        assert_eq!(available, budget.remaining());
    }

    #[test]
    fn long_basenames_fall_back_without_truncating_the_sort_key() {
        let mut rows = Rows::default();
        rows.spill_at = 0;
        for (i, suffix) in ["b", "a", "a"].into_iter().enumerate() {
            rows.put(
                i,
                Entry {
                    path: format!("{i}/{}{suffix}", "x".repeat(255)).into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        rows.finish().unwrap();
        let stop = AtomicBool::new(false);
        assert!(sort(&rows, &Query::default(), &stop).unwrap().is_none());
        assert_eq!(&rows.search("sort:name", &stop).unwrap()[..], &[1, 2, 0]);
    }
}
