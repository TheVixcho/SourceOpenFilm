//! Round-trip tests on real compiled files.
//!
//! The corpus is `assets/_raw/modding_corpus/` (git-ignored). Fill it with
//! compiled files extracted by Source2Viewer-CLI, for example:
//! `Source2Viewer-CLI -i <mod.vpk> -e vmdl_c,vmat_c -o assets/_raw/modding_corpus/<mod>/`.
//! When the folder is missing the tests pass without checking anything.

use std::path::{Path, PathBuf};

use super::kv3;
use super::resource::Resource;

fn corpus_files() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/_raw/modding_corpus");
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.ends_with("_c")) {
                out.push(p);
            }
        }
    }
    walk(&root, &mut out);
    out.sort();
    out
}

/// Header words that hold compressed sizes (they depend on the LZ4 encoder).
const COMPRESSED_WORDS: [usize; 4] = [13, 17, 19, 21];

#[test]
fn corpus_resources_round_trip() {
    for path in corpus_files() {
        let bytes = std::fs::read(&path).unwrap();
        let res = Resource::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(res.to_bytes() == bytes, "{}: container not byte-identical", path.display());
    }
}

#[test]
fn corpus_kv3_round_trip() {
    let mut checked = 0;
    let mut failures = Vec::new();
    for path in corpus_files() {
        let bytes = std::fs::read(&path).unwrap();
        let res = Resource::parse(&bytes).unwrap();
        for block in &res.blocks {
            if !kv3::is_kv3(&block.data) {
                continue;
            }
            let name = format!("{}:{}", path.file_name().unwrap().to_string_lossy(), block.kind_str());
            let words = kv3::header_words(&block.data).unwrap();
            if words[5] as i32 == kv3::COMPRESSION_ZSTD {
                continue; // copied unchanged by the writers
            }
            let doc = kv3::read(&block.data).unwrap_or_else(|e| panic!("{name}: read: {e}"));
            let out = kv3::write(&doc).unwrap_or_else(|e| panic!("{name}: write: {e}"));
            let a = kv3::raw_parts(&block.data).unwrap();
            let b = kv3::raw_parts(&out).unwrap_or_else(|e| panic!("{name}: reread: {e}"));
            let mut diffs = Vec::new();
            for i in 0..30 {
                if !COMPRESSED_WORDS.contains(&i) && a.header[i] != b.header[i] {
                    diffs.push(format!("word{i} @{}: {} vs {}", i * 4, a.header[i], b.header[i]));
                }
            }
            if a.buffer1 != b.buffer1 {
                diffs.push(format!("buffer1 differs ({} vs {} bytes)", a.buffer1.len(), b.buffer1.len()));
            }
            // Buffer 2 ends with the LZ4 blob frame sizes (word 17 bytes), which
            // depend on the encoder.
            let frames = a.header[17] as usize;
            let (a2, b2) = (&a.buffer2[..a.buffer2.len() - frames], &b.buffer2[..b.buffer2.len().saturating_sub(frames)]);
            if a2 != b2 {
                let at = a2.iter().zip(b2).position(|(x, y)| x != y);
                diffs.push(format!("buffer2 differs ({} vs {} bytes, first at {at:?})", a.buffer2.len(), b.buffer2.len()));
            }
            if a.blobs != b.blobs {
                diffs.push("blobs differ".into());
            }
            if kv3::read(&out).map(|d| d.root) != Ok(doc.root.clone()) {
                diffs.push("reread document differs".into());
            }
            if !diffs.is_empty() {
                failures.push(format!("{name}: {}", diffs.join("; ")));
            }
            checked += 1;
        }
    }
    eprintln!("checked {checked} KV3 blocks");
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}


/// Rewrites every corpus file (all non-Zstd KV3 blocks re-encoded) into
/// `SOF_REWRITE_OUT`, keeping relative paths, so an external decoder can
/// compare them with the originals:
/// `SOF_REWRITE_OUT=/tmp/x cargo test rewrite_corpus -- --ignored`
#[test]
#[ignore]
fn rewrite_corpus() {
    let out_root = PathBuf::from(std::env::var("SOF_REWRITE_OUT").expect("SOF_REWRITE_OUT"));
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/_raw/modding_corpus");
    for path in corpus_files() {
        let mut res = Resource::parse(&std::fs::read(&path).unwrap()).unwrap();
        for block in &mut res.blocks {
            if kv3::is_kv3(&block.data) && kv3::header_words(&block.data).unwrap()[5] as i32 != kv3::COMPRESSION_ZSTD {
                block.data = kv3::write(&kv3::read(&block.data).unwrap()).unwrap();
            }
        }
        let dest = out_root.join(path.canonicalize().unwrap().strip_prefix(corpus.canonicalize().unwrap()).unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(dest, res.to_bytes()).unwrap();
    }
}

fn schema(n: &kv3::Node, path: &str, out: &mut std::collections::BTreeMap<String, String>) {
    use kv3::Val;
    let t = &n.tag;
    let desc = |v: &str| format!("k{}{}{} {}", t.kind, t.flag.map(|f| format!(" f{f}")).unwrap_or_default(), t.spec.map(|f| format!(" s{f}")).unwrap_or_default(), v);
    match &n.val {
        Val::Object(m) => { out.entry(path.into()).or_insert_with(|| desc(&format!("{{{}}}", m.len()))); for (k, c) in m { schema(c, &format!("{path}.{k}"), out) } }
        Val::Array(v) => { out.entry(path.into()).or_insert_with(|| desc(&format!("[{}]", v.len()))); for c in v { schema(c, &format!("{path}[]"), out) } }
        Val::Typed { elem, items } => {
            let scalar = !matches!(elem.kind, 6 | 7 | 8 | 9 | 10 | 24 | 25);
            if scalar {
                let s: Vec<String> = items.iter().take(4).map(|c| format!("{:?}", c.val)).collect();
                out.entry(path.into()).or_insert_with(|| desc(&format!("typed e{} [{}] {}", elem.kind, items.len(), s.join(","))));
            } else {
                out.entry(path.into()).or_insert_with(|| desc(&format!("typed e{} [{}]", elem.kind, items.len())));
                for c in items { schema(c, &format!("{path}[]"), out) }
            }
        }
        v => { out.entry(path.into()).or_insert_with(|| desc(&format!("{:?}", v).chars().take(90).collect::<String>())); }
    }
}

/// `SOF_SCHEMA_FILE=<name> SOF_SCHEMA_BLOCK=DATA cargo test schema_dump -- --ignored --nocapture`
#[test]
#[ignore]
fn schema_dump() {
    let file = std::env::var("SOF_SCHEMA_FILE").unwrap_or("drifter.vmdl_c".into());
    let block = std::env::var("SOF_SCHEMA_BLOCK").unwrap_or("DATA".into());
    for path in corpus_files() {
        if path.file_name().unwrap().to_string_lossy() != file { continue }
        let res = Resource::parse(&std::fs::read(&path).unwrap()).unwrap();
        for (i, b) in res.blocks.iter().enumerate() {
            if b.kind_str() != block { continue }
            let mut m = Default::default();
            schema(&kv3::read(&b.data).unwrap().root, "", &mut m);
            eprintln!("=== {file} block #{i} {block}");
            for (k, v) in m { eprintln!("SCHEMA {k} = {v}"); }
        }
    }
}

#[test]
fn corpus_rerl_ids_are_murmur64b() {
    let mut n = 0;
    for path in corpus_files() {
        let res = Resource::parse(&std::fs::read(&path).unwrap()).unwrap();
        if let Some(b) = res.block("RERL") {
            for (id, name) in super::rerl::parse(&b.data).unwrap() {
                assert_eq!(id, super::rerl::resource_id(&name), "{name} in {}", path.display());
                n += 1;
            }
        }
    }
    eprintln!("checked {n} RERL ids");
}

#[test]
fn corpus_rerl_rewrites_byte_identical() {
    for path in corpus_files() {
        let res = Resource::parse(&std::fs::read(&path).unwrap()).unwrap();
        let Some(b) = res.block("RERL") else { continue };
        let entries = super::rerl::parse(&b.data).unwrap();
        assert!(super::rerl::write(&entries) == b.data, "{}: RERL rewrite differs", path.display());
    }
}

/// `SOF_KV3_FILE=<path to a compiled file> cargo test kv3_dump -- --ignored --nocapture`
#[test]
#[ignore]
fn kv3_dump() {
    let path = std::env::var("SOF_KV3_FILE").unwrap();
    let res = Resource::parse(&std::fs::read(&path).unwrap()).unwrap();
    for b in &res.blocks {
        eprintln!("=== block {} ({} bytes)", b.kind_str(), b.data.len());
        if kv3::is_kv3(&b.data) {
            eprintln!("{:#?}", kv3::read(&b.data).unwrap().root);
        } else if b.kind_str() == "RERL" {
            for (id, p) in super::rerl::parse(&b.data).unwrap() {
                eprintln!("  {id:016x} {p}");
            }
        }
    }
}

/// `SOF_VTEX_FILE=<vtex_c> cargo test vtex_stats -- --ignored --nocapture`: size, format, channel stats.
#[test]
#[ignore]
fn vtex_stats() {
    let path = std::env::var("SOF_VTEX_FILE").unwrap();
    let vt = super::vtex::Vtex::parse(std::fs::read(&path).unwrap()).unwrap();
    let px = vt.decode_rgba();
    let n = (px.len() / 4) as f64;
    eprintln!("{}x{} {:?} mips {}", vt.width, vt.height, vt.format, vt.mips);
    for c in 0..4 {
        let vals: Vec<u8> = px.chunks_exact(4).map(|p| p[c]).collect();
        let mean = vals.iter().map(|&v| v as f64).sum::<f64>() / n;
        let (mn, mx) = (vals.iter().min().unwrap(), vals.iter().max().unwrap());
        eprintln!("ch{c}: mean {mean:.1} min {mn} max {mx}");
    }
}
