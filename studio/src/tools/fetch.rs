//! HTTPS download with a SHA-256 check, and safe extraction of zip, tar.gz and
//! tar.xz archives (nothing may be written outside the destination folder).

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const AGENT: &str = "SourceOpenFilm-tools";

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(60)).user_agent(AGENT).build()
}

/// GET a JSON document (GitHub API).
pub fn get_json(url: &str) -> Result<Value, String> {
    let resp = agent().get(url).set("Accept", "application/vnd.github+json").call().map_err(|e| format!("{url}: {e}"))?;
    serde_json::from_reader(resp.into_reader()).map_err(|e| format!("{url}: {e}"))
}

/// Download `url` into `dest` (written as `dest.part`, renamed when complete and
/// verified). `on` gets (bytes so far, total bytes or 0).
pub fn download(url: &str, dest: &Path, sha256: Option<&str>, on: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let resp = agent().get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let part = dest.with_extension("part");
    let result = (|| -> Result<(), String> {
        let mut out = BufWriter::new(File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?);
        let mut reader = resp.into_reader();
        let mut hash = Sha256::new();
        let (mut buf, mut done) = (vec![0u8; 64 * 1024], 0u64);
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("download interrupted: {e}"))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
            done += n as u64;
            on(done, total);
        }
        out.flush().map_err(|e| e.to_string())?;
        if let Some(want) = sha256 {
            let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if !got.eq_ignore_ascii_case(want) {
                return Err(format!("the downloaded file is corrupt or was altered (SHA-256 {got}, expected {want})"));
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => fs::rename(&part, dest).map_err(|e| format!("{}: {e}", dest.display())),
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

/// `dest` joined with an archive entry's path, refusing anything that would land
/// outside `dest` (absolute paths, `..`, drive prefixes).
pub fn safe_join(dest: &Path, entry: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut out = dest.to_path_buf();
    for c in entry.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Extract `archive` into `dest` (by file extension: .zip, .tar.gz, .tar.xz).
/// `on` gets the fraction done (0..1).
pub fn extract(archive: &Path, dest: &Path, on: &mut dyn FnMut(f32)) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let name = archive.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    if name.ends_with(".zip") {
        extract_zip(archive, dest, on)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let f = BufReader::new(File::open(archive).map_err(|e| e.to_string())?);
        let size = fs::metadata(archive).map(|m| m.len()).unwrap_or(1).max(1);
        extract_tar(flate2::read::GzDecoder::new(CountRead { inner: f, n: 0, size, on }), dest)
    } else if name.ends_with(".tar.xz") {
        // The xz decoder writes the plain tar next to the archive, then it is unpacked.
        let tar_path = archive.with_extension("tar");
        let result = (|| -> Result<(), String> {
            let mut input = BufReader::new(File::open(archive).map_err(|e| e.to_string())?);
            let mut out = BufWriter::new(File::create(&tar_path).map_err(|e| e.to_string())?);
            lzma_rs::xz_decompress(&mut input, &mut out).map_err(|e| format!("{}: {e:?}", archive.display()))?;
            out.flush().map_err(|e| e.to_string())?;
            drop(out);
            on(0.5);
            extract_tar(BufReader::new(File::open(&tar_path).map_err(|e| e.to_string())?), dest)
        })();
        let _ = fs::remove_file(&tar_path);
        result
    } else {
        Err(format!("unknown archive type: {name}"))
    }
}

/// Reader that reports how much of the compressed file was consumed.
struct CountRead<'a, R> {
    inner: R,
    n: u64,
    size: u64,
    on: &'a mut dyn FnMut(f32),
}

impl<R: Read> Read for CountRead<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.n += n as u64;
        (self.on)((self.n as f32 / self.size as f32).min(1.0));
        Ok(n)
    }
}

fn extract_tar<R: Read>(reader: R, dest: &Path) -> Result<(), String> {
    let mut ar = tar::Archive::new(reader);
    ar.set_preserve_permissions(true);
    for entry in ar.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        if safe_join(dest, &path).is_none() {
            return Err(format!("unsafe path in the archive: {}", path.display()));
        }
        // `unpack_in` also refuses links that point outside `dest`.
        entry.unpack_in(dest).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn extract_zip(archive: &Path, dest: &Path, on: &mut dyn FnMut(f32)) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive).map_err(|e| e.to_string())?)).map_err(|e| e.to_string())?;
    let n = zip.len().max(1);
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        let rel = f.enclosed_name().ok_or_else(|| format!("unsafe path in the archive: {}", f.name()))?;
        let out = safe_join(dest, &rel).ok_or_else(|| format!("unsafe path in the archive: {}", f.name()))?;
        if f.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut w = BufWriter::new(File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?);
            io::copy(&mut f, &mut w).map_err(|e| format!("{}: {e}", out.display()))?;
            #[cfg(unix)]
            if let Some(mode) = f.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777));
            }
        }
        on((i + 1) as f32 / n as f32);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sof_fetch_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let d = Path::new("/p/tools/x");
        assert_eq!(safe_join(d, Path::new("a/b.txt")), Some(d.join("a/b.txt")));
        assert_eq!(safe_join(d, Path::new("./a")), Some(d.join("a")));
        assert!(safe_join(d, Path::new("../evil")).is_none());
        assert!(safe_join(d, Path::new("/etc/passwd")).is_none());
        assert!(safe_join(d, Path::new("a/../../evil")).is_none());
    }

    #[test]
    fn zip_and_tar_gz_round_trip_with_exec_bit() {
        let t = tmp("rt");
        // zip
        let zp = t.join("a.zip");
        {
            let mut w = zip::ZipWriter::new(File::create(&zp).unwrap());
            let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            w.start_file("top/bin/tool", o).unwrap();
            w.write_all(b"#!/bin/sh\n").unwrap();
            w.finish().unwrap();
        }
        let out = t.join("zip_out");
        extract(&zp, &out, &mut |_| {}).unwrap();
        assert!(out.join("top/bin/tool").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(out.join("top/bin/tool")).unwrap().permissions().mode() & 0o111, 0o111);
        }
        // tar.gz
        let tp = t.join("b.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(File::create(&tp).unwrap(), flate2::Compression::fast());
            let mut b = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.set_size(3);
            h.set_mode(0o755);
            h.set_cksum();
            b.append_data(&mut h, "python/bin/python3", &b"abc"[..]).unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        let out = t.join("tar_out");
        extract(&tp, &out, &mut |_| {}).unwrap();
        assert_eq!(fs::read(out.join("python/bin/python3")).unwrap(), b"abc");
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn tar_with_parent_dir_entry_is_refused() {
        let t = tmp("evil");
        let tp = t.join("evil.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(File::create(&tp).unwrap(), flate2::Compression::fast());
            let mut b = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.set_size(1);
            h.set_mode(0o644);
            // `append_data` would reject `..`; write the name by hand like a hostile archive would.
            h.as_old_mut().name[..9].copy_from_slice(b"../escape");
            h.set_cksum();
            b.append(&h, &b"x"[..]).unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        let out = t.join("out");
        assert!(extract(&tp, &out, &mut |_| {}).is_err());
        assert!(!t.join("escape").exists());
        let _ = fs::remove_dir_all(&t);
    }
}
