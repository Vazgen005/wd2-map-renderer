use crate::{
    archive::{self, Entry},
    write,
};
use anyhow::{Result, ensure};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::Path,
};
use walkdir::WalkDir;
pub fn scan(root: &Path) -> Result<()> {
    let project = std::env::current_dir()?;
    let mut files = vec![];
    let mut candidates = vec![];
    let mut ext = BTreeMap::new();
    let terms = regex::Regex::new(
        "(?i)map|road|world|nav|terrain|water|sector|district|tile|san_francisco|patch|dlc|cache|preload|hires|sound|russian",
    )?;
    for item in WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.path() != project)
    {
        let f = item?;
        if !f.file_type().is_file() {
            continue;
        }
        let p = f.path();
        let rel = p.strip_prefix(root)?;
        let x = p
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        *ext.entry(x.clone()).or_insert(0usize) += 1;
        let mut b = [0; 16];
        let n = fs::File::open(p)?.read(&mut b)?;
        let kind = match &b[..n] {
            [53, 84, 65, 70, ..] => "FAT5",
            [77, 90, ..] => "PE candidate",
            _ if x == "dat" => "payload candidate",
            _ => "unknown",
        };
        let pair = match x.as_str() {
            "fat" => Some(rel.with_extension("dat")),
            "dat" => Some(rel.with_extension("fat")),
            _ => None,
        };
        let row = json!({"path":rel,"extension":x,"size":f.metadata()?.len(),"magic":format!("{:02x?}",&b[..n]),"type":kind,"pair":pair,"patterns":terms.find_iter(&rel.to_string_lossy()).map(|m|m.as_str()).collect::<Vec<_>>()});
        if x == "fat" {
            candidates.push(row.clone())
        }
        files.push(row);
    }
    write(
        "reports/installation_inventory.json",
        serde_json::to_vec_pretty(&files)?,
    )?;
    write(
        "reports/archive_candidates.json",
        serde_json::to_vec_pretty(&candidates)?,
    )?;
    write(
        "reports/file_extensions.csv",
        format!(
            "extension,count\n{}",
            ext.iter()
                .map(|(x, n)| format!("{x},{n}\n"))
                .collect::<String>()
        ),
    )?;
    write(
        "reports/reconnaissance.md",
        format!(
            "{} files, {} FAT candidates. See archive_candidates.json for siblings. Search common and patch archives as well as data_win64/worlds/san_francisco; world name alone misses UI geometry.\n",
            files.len(),
            candidates.len()
        ),
    )
}
pub fn load(root: &Path, force: bool) -> Result<(Vec<Entry>, String, bool)> {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    for dir in [root.join("data_win64"), "temporary/names".into()] {
        if !dir.exists() {
            continue;
        }
        for f in WalkDir::new(dir).sort_by_file_name() {
            let f = f?;
            if f.path()
                .extension()
                .is_some_and(|x| x == "dat" || x == "fat" || x == "filelist" || x == "xbg")
            {
                f.path().hash(&mut h);
                let m = f.metadata()?;
                m.len().hash(&mut h);
                m.modified()?.hash(&mut h);
            }
        }
    }
    let key = format!("{:x}", h.finish());
    let p = format!("cache/index-v2-{key}.bin");
    if !force && Path::new(&p).is_file() {
        let entries = bincode::deserialize(&fs::read(&p)?)?;
        return Ok((entries, key, true));
    }
    let entries = archive::index(root)?;
    ensure!(!entries.is_empty(), "no archive entries");
    write(&p, bincode::serialize(&entries)?)?;
    Ok((entries, key, false))
}
pub fn report(root: &Path, entries: &[Entry]) -> Result<()> {
    // Keep unplaced internal identifiers separate from cartographic geometry.
    let districts = archive::hash(r"generated\databases\generic\districts.lib");
    if let Some(e) = entries
        .iter()
        .find(|e| e.id == districts && e.archive == "data_win64/common.fat")
    {
        let b = e.read(root)?;
        let re = regex::bytes::Regex::new(r"WD2_(?:AreaOfInterests|Cities)\.[ -~]+")?;
        let names: Vec<_> = re
            .find_iter(&b)
            .map(|m| String::from_utf8_lossy(m.as_bytes()))
            .collect();
        write(
            "reports/unplaced_names.json",
            serde_json::to_vec_pretty(
                &json!({"archive":e.archive,"id":format!("{districts:x}"),"internal_strings":names}),
            )?,
        )?;
    }
    let mut stats = BTreeMap::new();
    let mut types = BTreeMap::new();
    let mut ids = HashMap::new();
    let mut unresolved = vec![];
    let mut matches = String::new();
    let re = regex::Regex::new(
        "(?i)map|radar|nav|road|street|traffic|spline|path|graph|junction|intersection|highway|freeway|bridge|tunnel|terrain|height|water|coast|ocean|river|district|city|region|sector|cell|tile|chunk|streaming|building|structure|footprint|vegetation|landmark|location|poi|localization|gps|hud|cartograph|oakland|silicon|marin|bay",
    )?;
    for e in entries {
        let s = stats.entry(&e.archive).or_insert([0usize; 5]);
        s[0] += 1;
        s[1 + e.codec as usize] += 1;
        *ids.entry(e.id).or_insert(0usize) += 1;
        if e.name.is_empty() {
            unresolved.push(format!("{:016x}", e.id));
            s[4] += 1
        } else if re.is_match(&e.name) {
            matches += &format!("{:016x}\t{}\t{}\n", e.id, e.archive, e.name)
        }
        *types
            .entry(e.name.rsplit('.').next().unwrap_or(""))
            .or_insert(0usize) += 1;
    }
    write("reports/map_candidates.tsv", matches)?;
    write(
        "reports/resource_types.csv",
        format!(
            "extension,count\n{}",
            types
                .iter()
                .map(|(x, n)| format!("{x},{n}\n"))
                .collect::<String>()
        ),
    )?;
    write(
        "reports/unresolved_resources.json",
        serde_json::to_vec(&unresolved)?,
    )?;
    write(
        "reports/archive_statistics.json",
        serde_json::to_vec_pretty(
            &json!({"entries":entries.len(),"unique":ids.len(),"duplicate_ids":ids.values().filter(|&&n|n>1).count(),"unresolved":unresolved.len(),"columns":["entries","stored","codec1","lz4lw","unknown_names"],"nonempty":stats}),
        )?,
    )
}
