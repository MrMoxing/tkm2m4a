//! 全民K歌 .tkm 解密核心库（Rust / C ABI）
//!
//! 导出给 dlopen / JNI / CLI 调用的 C 函数：
//!   tkm_decrypt_file, tkm_meta, tkm_build_list, tkm_export_list

use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::raw::{c_char, c_double, c_int};
use std::path::{Path, PathBuf};

/// libm4adec.so @ 0x51090, 256 bytes (byte_51090)
const KEY_TABLE: [u8; 256] = [
    0x77, 0x48, 0x32, 0x73, 0xde, 0xf2, 0xc0, 0xc8, 0x95, 0xec, 0x30, 0xb2, 0x51, 0xc3, 0xe1,
    0xa0, 0x9e, 0xe6, 0x9d, 0xcf, 0xfa, 0x7f, 0x14, 0xd1, 0xce, 0xb8, 0xdc, 0xc3, 0x4a, 0x67,
    0x93, 0xd6, 0x28, 0xc2, 0x91, 0x70, 0xca, 0x8d, 0xa2, 0xa4, 0xf0, 0x08, 0x61, 0x90, 0x7e,
    0x6f, 0xa2, 0xe0, 0xeb, 0xae, 0x3e, 0xb6, 0x67, 0xc7, 0x92, 0xf4, 0x91, 0xb5, 0xf6, 0x6c,
    0x5e, 0x84, 0x40, 0xf7, 0xf3, 0x1b, 0x02, 0x7f, 0xd5, 0xab, 0x41, 0x89, 0x28, 0xf4, 0x25,
    0xcc, 0x52, 0x11, 0xad, 0x43, 0x68, 0xa6, 0x41, 0x8b, 0x84, 0xb5, 0xff, 0x2c, 0x92, 0x4a,
    0x26, 0xd8, 0x47, 0x6a, 0x7c, 0x95, 0x61, 0xcc, 0xe6, 0xcb, 0xbb, 0x3f, 0x47, 0x58, 0x89,
    0x75, 0xc3, 0x75, 0xa1, 0xd9, 0xaf, 0xcc, 0x08, 0x73, 0x17, 0xdc, 0xaa, 0x9a, 0xa2, 0x16,
    0x41, 0xd8, 0xa2, 0x06, 0xc6, 0x8b, 0xfc, 0x66, 0x34, 0x9f, 0xcf, 0x18, 0x23, 0xa0, 0x0a,
    0x74, 0xe7, 0x2b, 0x27, 0x70, 0x92, 0xe9, 0xaf, 0x37, 0xe6, 0x8c, 0xa7, 0xbc, 0x62, 0x65,
    0x9c, 0xc2, 0x08, 0xc9, 0x88, 0xb3, 0xf3, 0x43, 0xac, 0x74, 0x2c, 0x0f, 0xd4, 0xaf, 0xa1,
    0xc3, 0x01, 0x64, 0x95, 0x4e, 0x48, 0x9f, 0xf4, 0x35, 0x78, 0x95, 0x7a, 0x39, 0xd6, 0x6a,
    0xa0, 0x6d, 0x40, 0xe8, 0x4f, 0xa8, 0xef, 0x11, 0x1d, 0xf3, 0x1b, 0x3f, 0x3f, 0x07, 0xdd,
    0x6f, 0x5b, 0x19, 0x30, 0x19, 0xfb, 0xef, 0x0e, 0x37, 0xf0, 0x0e, 0xcd, 0x16, 0x49, 0xfe,
    0x53, 0x47, 0x13, 0x1a, 0xbd, 0xa4, 0xf1, 0x40, 0x19, 0x60, 0x0e, 0xed, 0x68, 0x09, 0x06,
    0x5f, 0x4d, 0xcf, 0x3d, 0x1a, 0xfe, 0x20, 0x77, 0xe4, 0xd9, 0xda, 0xf9, 0xa4, 0x2b, 0x76,
    0x1c, 0x71, 0xdb, 0x00, 0xbc, 0xfd, 0x0c, 0x6c, 0xa5, 0x47, 0xf7, 0xf6, 0x00, 0x79, 0x4a,
    0x11,
];

#[derive(Default, Clone, Debug)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub duration: f64,
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// 按绝对文件偏移逐字节异或（加解密相同）。
fn transform(data: &mut [u8], offset: u64) {
    for (i, byte) in data.iter_mut().enumerate() {
        let mut pos = offset + i as u64;
        if pos >= 0x8000 {
            pos %= 0x7FFF;
        }
        let idx = ((pos.wrapping_mul(pos).wrapping_add(80923)) & 0xFF) as usize;
        *byte ^= KEY_TABLE[idx];
    }
}

/// 遍历 ISO-BMFF box，返回 (type, payload_start, box_end)。
fn iter_boxes<'a>(data: &'a [u8], start: usize, end: usize) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut pos = start;
    while pos + 8 <= end {
        let size = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        let typ = latin1(&data[pos + 4..pos + 8]);
        let mut header = 8;
        let mut box_size = size;
        if size == 1 {
            if pos + 16 > end {
                break;
            }
            box_size = u64::from_be_bytes(data[pos + 8..pos + 16].try_into().unwrap()) as usize;
            header = 16;
        } else if size == 0 {
            box_size = end - pos;
        }
        if box_size < header || pos + box_size > end {
            break;
        }
        out.push((typ, pos + header, pos + box_size));
        pos += box_size;
    }
    out
}

/// 递归收集 ilst 原子中的文本值。
fn collect_text(data: &[u8], start: usize, end: usize) -> String {
    for (typ, s, e) in iter_boxes(data, start, end) {
        if typ == "data" && e >= s + 8 {
            return String::from_utf8_lossy(&data[s + 8..e]).trim().to_string();
        }
        let nested = collect_text(data, s, e);
        if !nested.is_empty() {
            return nested;
        }
    }
    String::new()
}

fn parse_duration(data: &[u8], s: usize, e: usize) -> f64 {
    if e < s + 20 {
        return 0.0;
    }
    if data[s] == 0 {
        let ts = u32::from_be_bytes(data[s + 12..s + 16].try_into().unwrap());
        let dur = u32::from_be_bytes(data[s + 16..s + 20].try_into().unwrap());
        if ts > 0 { dur as f64 / ts as f64 } else { 0.0 }
    } else {
        if e < s + 32 {
            return 0.0;
        }
        let ts = u32::from_be_bytes(data[s + 20..s + 24].try_into().unwrap());
        let dur = u64::from_be_bytes(data[s + 24..s + 32].try_into().unwrap());
        if ts > 0 { dur as f64 / ts as f64 } else { 0.0 }
    }
}

fn meta_from_bytes(data: &[u8]) -> Meta {
    let mut meta = Meta::default();
    for (typ, s, e) in iter_boxes(data, 0, data.len()) {
        if typ != "moov" {
            continue;
        }
        for (t2, s2, e2) in iter_boxes(data, s, e) {
            if t2 == "mvhd" {
                meta.duration = parse_duration(data, s2, e2);
            }
            if t2 != "udta" {
                continue;
            }
            for (t3, s3, e3) in iter_boxes(data, s2, e2) {
                if t3 != "meta" || e3 < s3 + 4 {
                    continue;
                }
                for (t4, s4, e4) in iter_boxes(data, s3 + 4, e3) {
                    if t4 != "ilst" {
                        continue;
                    }
                    for (atom, sa, ea) in iter_boxes(data, s4, e4) {
                        let value = collect_text(data, sa, ea);
                        if value.is_empty() {
                            continue;
                        }
                        match atom.as_str() {
                            "©nam" => meta.title = value,
                            "©ART" => meta.artist = value,
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    meta
}

/// 从 .tkm 读取元数据：只解密前 256KB（moov 在文件头部）。
pub fn read_meta(path: &Path) -> io::Result<Meta> {
    let file = File::open(path)?;
    let mut buf = Vec::with_capacity(256 * 1024);
    file.take(256 * 1024).read_to_end(&mut buf)?;
    transform(&mut buf, 0);
    Ok(meta_from_bytes(&buf))
}

/// 完整解密 .tkm -> .m4a。
pub fn decrypt_file(input: &Path, output: &Path) -> io::Result<u64> {
    let mut reader = BufReader::new(File::open(input)?);
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut writer = BufWriter::new(File::create(output)?);
    let chunk_size = 1usize << 20;
    let mut buf = vec![0u8; chunk_size];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        transform(&mut buf[..n], total);
        writer.write_all(&buf[..n])?;
        total += n as u64;
    }
    writer.flush()?;
    Ok(total)
}

/// 极简 JSON 字符串字段提取，避免外部依赖。
fn json_string(src: &str, key: &str) -> Option<String> {
    let pat = format!("\"{}\"", key);
    let idx = src.find(&pat)? + pat.len();
    let rest = &src[idx..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest[1..].chars() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '/' => out.push('/'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            break;
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn sanitize_name(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "未知".to_string()
    } else {
        trimmed.to_string()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    /// 伴奏（默认类别）
    Accompaniment,
    /// 原唱
    Original,
}

#[derive(Clone)]
struct Entry {
    name: String,
    path: PathBuf,
    kind: Kind,
}

/// 扫描目录内所有 .tkm，返回 (真实名称, 路径, 类别)。
/// 通过 info/*.info 的 SongFileId（原唱）与 FileId/ObbligatoId（伴奏）区分；
/// 未被标记为原唱的一律按伴奏处理。
fn find_entries(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut originals = HashSet::new();
    let mut accompanied = HashSet::new();

    // info 可能在本目录，也可能在上一级（App 实际结构：files/info 与 files/obbligato 同级）
    let mut info_dirs = vec![dir.join("info")];
    if let Some(parent) = dir.parent() {
        info_dirs.push(parent.join("info"));
    }
    for info_dir in info_dirs {
        if let Ok(rd) = fs::read_dir(info_dir) {
            for item in rd.flatten() {
                let path = item.path();
                if path.extension().and_then(|x| x.to_str()) != Some("info") {
                    continue;
                }
                let src = fs::read_to_string(&path).unwrap_or_default();
                if let Some(id) = json_string(&src, "SongFileId") {
                    originals.insert(id);
                }
                if let Some(id) = json_string(&src, "FileId") {
                    accompanied.insert(id);
                } else if let Some(id) = json_string(&src, "ObbligatoId") {
                    accompanied.insert(id);
                }
            }
        }
    }

    let mut entries = Vec::new();
    for item in fs::read_dir(dir)?.flatten() {
        let path = item.path();
        if path.extension().and_then(|x| x.to_str()) != Some("tkm") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|x| x.to_str())
            .unwrap_or_default()
            .to_string();
        let kind = if originals.contains(&stem) && !accompanied.contains(&stem) {
            Kind::Original
        } else {
            Kind::Accompaniment
        };
        let meta = read_meta(&path).unwrap_or_default();
        let base = if !meta.title.is_empty() && !meta.artist.is_empty() {
            format!("{} - {}", meta.artist, meta.title)
        } else if !meta.title.is_empty() {
            meta.title.clone()
        } else {
            stem.clone()
        };
        entries.push(Entry {
            name: sanitize_name(&base),
            path,
            kind,
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.kind.cmp(&b.kind)));
    Ok(entries)
}

/// 让列表中的每一行都能唯一指向一个文件：
/// 1. 跨类别同名（同一首歌既有原唱又有伴奏）→ 追加 (原唱)/(伴奏)；
/// 2. 同类别仍重名 → 追加 (2)、(3)…
/// 生成列表与按列表导出必须使用同一套规则，否则改名后匹配不上。
fn disambiguate(entries: &mut [Entry]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for e in entries.iter() {
        *counts.entry(e.name.clone()).or_insert(0) += 1;
    }
    for e in entries.iter_mut() {
        if counts.get(&e.name).copied().unwrap_or(0) > 1 {
            let suffix = if e.kind == Kind::Original { " (原唱)" } else { " (伴奏)" };
            e.name.push_str(suffix);
        }
    }
    entries.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.name.cmp(&b.name)));

    let mut seen: HashSet<String> = HashSet::new();
    for e in entries.iter_mut() {
        if !seen.contains(&e.name) {
            seen.insert(e.name.clone());
            continue;
        }
        let base = e.name.clone();
        let mut seq = 2;
        loop {
            let candidate = format!("{} ({})", base, seq);
            if seen.insert(candidate.clone()) {
                e.name = candidate;
                break;
            }
            seq += 1;
        }
    }
}

/// 生成 tkmList.txt：用 #伴奏 / #原唱 分区，每行一个真实歌名。
/// 返回 (伴奏数, 原唱数)。
pub fn build_list(dir: &Path, list_path: &Path) -> io::Result<(usize, usize)> {
    let mut entries = find_entries(dir)?;
    disambiguate(&mut entries);

    let mut file = BufWriter::new(File::create(list_path)?);
    writeln!(file, "#伴奏")?;
    let mut acc = 0usize;
    for e in entries.iter().filter(|e| e.kind == Kind::Accompaniment) {
        writeln!(file, "{}", e.name)?;
        acc += 1;
    }
    writeln!(file, "#原唱")?;
    let mut orig = 0usize;
    for e in entries.iter().filter(|e| e.kind == Kind::Original) {
        writeln!(file, "{}", e.name)?;
        orig += 1;
    }
    file.flush()?;
    Ok((acc, orig))
}

/// 按 tkmList.txt 保留的歌名导出 .m4a 到 out_dir。
/// 以 # 开头的行是分类标题/注释，会被忽略；两类歌曲都可导出。
pub fn export_list(dir: &Path, list_path: &Path, out_dir: &Path) -> io::Result<usize> {
    let selected: HashSet<String> = fs::read_to_string(list_path)?
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    fs::create_dir_all(out_dir)?;

    let mut entries = find_entries(dir)?;
    disambiguate(&mut entries);

    let mut used = HashSet::new();
    let mut count = 0usize;
    for entry in entries {
        if !selected.contains(&entry.name) {
            continue;
        }
        let mut name = entry.name.clone();
        let mut seq = 2;
        while used.contains(&name) {
            name = format!("{} ({})", entry.name, seq);
            seq += 1;
        }
        used.insert(name.clone());
        let output = out_dir.join(format!("{}.m4a", name));
        decrypt_file(&entry.path, &output)?;
        count += 1;
    }
    Ok(count)
}

fn path_from_ptr(ptr: *const c_char) -> Result<PathBuf, String> {
    if ptr.is_null() {
        return Err("null path".to_string());
    }
    let cstr = unsafe { CStr::from_ptr(ptr) };
    Ok(PathBuf::from(cstr.to_string_lossy().into_owned()))
}

fn write_cstr(value: &str, buf: *mut c_char, cap: usize) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let bytes = value.as_bytes();
    let n = bytes.len().min(cap - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, n);
        *buf.add(n) = 0;
    }
}

#[no_mangle]
pub extern "C" fn tkm_decrypt_file(input: *const c_char, output: *const c_char) -> c_int {
    let result = (|| -> Result<(), String> {
        let input = path_from_ptr(input)?;
        let output = path_from_ptr(output)?;
        decrypt_file(&input, &output).map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("tkm_decrypt_file: {}", e);
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn tkm_meta(
    input: *const c_char,
    title: *mut c_char,
    title_cap: usize,
    artist: *mut c_char,
    artist_cap: usize,
    duration: *mut c_double,
) -> c_int {
    let result = (|| -> Result<Meta, String> {
        let input = path_from_ptr(input)?;
        read_meta(&input).map_err(|e| e.to_string())
    })();
    match result {
        Ok(meta) => {
            write_cstr(&meta.title, title, title_cap);
            write_cstr(&meta.artist, artist, artist_cap);
            if !duration.is_null() {
                unsafe { *duration = meta.duration };
            }
            0
        }
        Err(e) => {
            eprintln!("tkm_meta: {}", e);
            1
        }
    }
}

/// 兼容旧调用：返回总数（伴奏 + 原唱）。
#[no_mangle]
pub extern "C" fn tkm_build_list(dir: *const c_char, list_path: *const c_char) -> c_int {
    tkm_build_list_ex(dir, list_path, std::ptr::null_mut(), std::ptr::null_mut())
}

/// 生成分组列表，并通过 out 参数返回伴奏数、原唱数。
#[no_mangle]
pub extern "C" fn tkm_build_list_ex(
    dir: *const c_char,
    list_path: *const c_char,
    acc_count: *mut c_int,
    orig_count: *mut c_int,
) -> c_int {
    let result = (|| -> Result<(usize, usize), String> {
        let dir = path_from_ptr(dir)?;
        let list_path = path_from_ptr(list_path)?;
        build_list(&dir, &list_path).map_err(|e| e.to_string())
    })();
    match result {
        Ok((acc, orig)) => {
            if !acc_count.is_null() {
                unsafe { *acc_count = acc as c_int };
            }
            if !orig_count.is_null() {
                unsafe { *orig_count = orig as c_int };
            }
            (acc + orig) as c_int
        }
        Err(e) => {
            eprintln!("tkm_build_list: {}", e);
            -1
        }
    }
}

#[no_mangle]
pub extern "C" fn tkm_export_list(
    dir: *const c_char,
    list_path: *const c_char,
    out_dir: *const c_char,
) -> c_int {
    let result = (|| -> Result<usize, String> {
        let dir = path_from_ptr(dir)?;
        let list_path = path_from_ptr(list_path)?;
        let out_dir = path_from_ptr(out_dir)?;
        export_list(&dir, &list_path, &out_dir).map_err(|e| e.to_string())
    })();
    match result {
        Ok(n) => n as c_int,
        Err(e) => {
            eprintln!("tkm_export_list: {}", e);
            -1
        }
    }
}

/// 供 CLI selftest 使用：校验密钥表首尾。
#[no_mangle]
pub extern "C" fn tkm_selftest() -> c_int {
    let mut data = vec![0u8; 0x8100];
    for (i, b) in data.iter_mut().enumerate() {
        *b = (i * 7) as u8;
    }
    let original = data.clone();
    transform(&mut data, 0);
    transform(&mut data, 0);
    if data == original && KEY_TABLE[0] == 0x77 && KEY_TABLE[255] == 0x11 {
        0
    } else {
        1
    }
}
