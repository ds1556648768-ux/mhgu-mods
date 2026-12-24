use super::{LIMIT, Mode};
use anyhow::{Context, Result, ensure};
use eldenring_resource::{
    bhd5::{self, FileMetadata, FileRange, FileRecord, Index},
    vfs::{self, VfsPath},
};

pub fn inspect_file(input: &VfsPath, paths: &[String], mode: Mode) -> Result<()> {
    let name = input.filename();
    let bytes = vfs::read(input, LIMIT)?;
    let directory = bhd5::index_bytes(&name, &bytes)?;
    // The BDT is optional. Only stat it, never read the payload.
    let stem = name.rsplit_once('.').context("missing BHD extension")?.0;
    let data = input.parent().join(format!("{stem}.bdt"))?;
    let len = data
        .exists()?
        .then(|| data.metadata())
        .transpose()?
        .map(|m| m.len);
    inspect(&directory, len, paths, mode)
}

pub fn inspect(bytes: &[u8], bdt_len: Option<u64>, paths: &[String], mode: Mode) -> Result<()> {
    let index = Index::parse(bytes)?;
    ensure!(index.to_bytes()? == bytes, "BHD5 reconstruction mismatch");
    let dictionary;
    let names = if paths.first().is_some_and(|p| p == "--dictionary") {
        ensure!(paths.len() == 2, "expected --dictionary <UTF-8 path list>");
        let path = vfs::physical_file(paths[1].as_ref())?;
        dictionary =
            String::from_utf8(vfs::read(&path, LIMIT)?).context("invalid UTF-8 path list")?;
        Some(index.resolve_names(&dictionary))
    } else {
        None
    };
    let mut hashes = 0;
    let mut protected = 0;
    let mut padded_only = 0;
    let mut end = 0;
    for file in index.files() {
        let info = index.metadata(file)?;
        let range = file.stored_range(bdt_len.unwrap_or(u64::MAX))?;
        end = end.max(range.end);
        hashes += usize::from(info.digest.is_some());
        protected += usize::from(file.is_protected());
        padded_only += usize::from(file.size == 0 && file.padded_size != 0);
        if let Some(names) = &names {
            let candidates = names.get(&file.path_hash);
            let label =
                candidates.map(|paths| paths.iter().copied().collect::<Vec<_>>().join(" | "));
            print_file(label.as_deref().unwrap_or("<unknown>"), file, &info);
        } else if paths.is_empty() && matches!(mode, Mode::Sample) {
            print_file("", file, &info);
        }
    }
    println!(
        "BHD5   {} bytes, {} buckets, {} files, {hashes} with hashes, {protected} protected, {padded_only} padded size only",
        index.header.file_size,
        index.buckets.len(),
        index.files().count()
    );
    if let Some(len) = bdt_len {
        println!("BDT    last entry ends at {end}, file length {len}");
    }
    if let Some(names) = names {
        let ambiguous = names.values().filter(|paths| paths.len() > 1).count();
        let unknown = index.files().count() - names.len();
        println!(
            "Paths  {} matched, {ambiguous} ambiguous, {unknown} unknown",
            names.len()
        );
        return Ok(());
    }
    for path in paths {
        let file = index
            .lookup(path)
            .with_context(|| format!("missing BHD5 path {path}"))?;
        print_file(path, file, &index.metadata(file)?);
    }
    Ok(())
}

fn print_file(path: &str, file: &FileRecord, info: &FileMetadata) {
    let active = |ranges: &[FileRange]| ranges.iter().filter(|r| r.start < r.end).count();
    println!(
        "{:#018x}  offset={} size={} padded={} hash_ranges={}/{} protected_ranges={}/{}  {path}",
        file.path_hash,
        file.offset,
        file.size,
        file.padded_size,
        active(&info.hash_ranges),
        info.hash_ranges.len(),
        active(&info.protected_ranges),
        info.protected_ranges.len()
    );
}
