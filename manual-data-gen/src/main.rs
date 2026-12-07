use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use anyhow::{Context, bail};
use manual_data_gen::{AdcVrselOption, DocType, Memory, MemoryAccess, MemoryMapping};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// Manually entered data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualFile {
    /// Documentation for the chip.
    pub docs: BTreeMap<DocType, String>,

    /// [`Memory::flash`](manual_data_gen::Memory::flash)
    #[serde(default)]
    pub flash: BTreeMap<String, BTreeMap<MemoryAccess, MemoryMapping>>,

    /// [`Memory::ram`](manual_data_gen::Memory::ram)
    #[serde(default)]
    pub ram: BTreeMap<String, BTreeMap<MemoryAccess, MemoryMapping>>,

    /// MSPM0/33 specific data.
    pub msp: Option<MspData>,
}

/// MSPM0/33 specific data
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MspData {
    pub adc: MspAdcData,

    /// ROM functions available on this chip and their address.
    #[serde(default)]
    pub rom_functions: BTreeMap<String, u32>,
}

/// MSPM0/33 specific ADC data
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MspAdcData {
    pub vrsel: AdcVrselOption,

    /// Mapping from ADC instance to channel connected to the temp sensor.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub temp_channel: BTreeMap<String, u8>,

    /// Mapping from ADC instance to channel connected to the supply/battery monitor channel.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub supply_channel: BTreeMap<String, u8>,

    /// Mapping from ADC instance to channel connected to a VREF.
    ///
    /// Some chips may have multiple VREFs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vref_channels: BTreeMap<String, BTreeMap<String, u8>>,

    /// Mapping from ADC instance to channel connected to VBAT.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vbat_channel: BTreeMap<String, u8>,
}

fn main() -> anyhow::Result<()> {
    let output = PathBuf::from("build/data2");
    let data_dir = PathBuf::from("data");
    let data_manual_dir = data_dir.join("manual");
    let errata_dir = data_manual_dir.join("errata");

    let read_dir = fs::read_dir(&data_manual_dir).context("read manual data directory")?;
    let mut entries = Vec::new();

    for entry in read_dir {
        let entry = entry.context("get entry in manual data directory")?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .with_context(|| format!("check file type of {}", path.display()))?;
        let is_yaml = path.extension() == Some(OsStr::new("yaml"));

        if file_type.is_file() && is_yaml {
            entries.push(path);
        }
    }

    let errata = read_errata(&errata_dir).context("reading errata")?;

    // Remove error type
    let files = read_data(&entries).context("reading manual data")?;
    warn_missing_important_docs_and_validate_urls(&files);

    println!("Verifying MSP memory info is valid");
    warn_msp_memory_issues(&files);
    warn_msp_missing_common_adc_channels(&files);

    println!("Writing docs");
    write_docs(&output, &files)?;
    println!("Writing MSP rom functions");
    write_msp_rom_functions(&output, &files)?;
    println!("Writing MSP errata");
    write_msp_errata(&output, &files, &errata)?;

    println!("Writing all_errata.json");
    write_all_errata(&output, &errata)?;

    println!("Writing memory info");
    write_memory(&output, &files)?;

    Ok(())
}

fn read_data(entries: &[PathBuf]) -> anyhow::Result<Vec<(&PathBuf, ManualFile)>> {
    let files = entries
        .par_iter()
        .map(|path| {
            let file = match fs::File::open(path) {
                Ok(f) => f,
                Err(e) => {
                    return (
                        path,
                        Err(e).with_context(|| format!("opening {}", path.display())),
                    );
                }
            };

            let file = match serde_yaml::from_reader::<_, ManualFile>(file) {
                Ok(f) => f,
                Err(e) => {
                    return (
                        path,
                        Err(e).with_context(|| format!("deserialize {}", path.display())),
                    );
                }
            };

            (path, Ok(file))
        })
        .collect::<Vec<_>>();

    if files.iter().any(|(_, result)| result.is_err()) {
        println!("Error reading manual data files");

        for (path, result) in files.into_iter() {
            if let Err(err) = result {
                println!("For {}: {}", path.display(), err);
            }
        }

        bail!("Error reading sysconfig package data (see above)");
    }

    // Remove error type
    let files = files
        .into_iter()
        .map(|(path, result)| (path, result.unwrap()))
        .collect::<Vec<_>>();

    Ok(files)
}

fn read_errata(errata_path: &Path) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct ErrataFile {
        errata: Vec<String>,
    }

    let read_dir = fs::read_dir(errata_path).context("read errata")?;
    let mut errata = BTreeMap::new();

    for entry in read_dir {
        let entry = entry.context("get entry in manual data directory")?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .with_context(|| format!("check file type of {}", path.display()))?;
        let is_yaml = path.extension() == Some(OsStr::new("yaml"));

        if file_type.is_file() && is_yaml {
            let file = fs::File::open(&path).with_context(|| format!("open {}", path.display()))?;
            let file = serde_yaml::from_reader::<_, ErrataFile>(file)
                .with_context(|| format!("deserialize {}", path.display()))?;
            let name = path.with_extension("");
            let name = name
                .file_name()
                .with_context(|| format!("{} has no name without extension", path.display()))?
                .to_string_lossy();

            errata.insert(name.into(), file.errata);
        }
    }

    Ok(errata)
}

fn warn_msp_memory_issues(files: &Vec<(&PathBuf, ManualFile)>) {
    for (path, file) in files.iter() {
        let name = path.file_stem().unwrap().to_string_lossy();

        if !name.starts_with("mspm") {
            continue;
        }

        if file.ram.is_empty() {
            println!("warn: {name} ram has no regions");
            continue;
        }

        if file.flash.is_empty() {
            println!("warn: {name} flash has no regions");
            continue;
        }

        for (region, accesses) in file.ram.iter() {
            if accesses.is_empty() {
                println!("warn: {name} ram region \"{region}\" has no access mappings defined");
                continue;
            }

            if !accesses.keys().any(|&v| v != MemoryAccess::Code) {
                println!("warn: {name} ram region \"{region}\" has no non-code mappings defined");
            }

            for (&access, mapping) in accesses.iter() {
                if let Some(ref retention) = mapping.retention {
                    const VALID_RETENIONS: &[&str] = &["sleep", "stop", "standby"];

                    if !VALID_RETENIONS.contains(&retention.as_str()) {
                        println!(
                            "warn: {name} ram region \"{region}\" defines \"{access:?}\" mapping with invalid retention \"{retention}\""
                        );
                    }
                }

                if access == MemoryAccess::Code {
                    // If a ECC/parity code region is defined, an ECC or parity region must exist.
                    if !accesses.contains_key(&MemoryAccess::Ecc)
                        && !accesses.contains_key(&MemoryAccess::Parity)
                    {
                        println!(
                            "warn: {name} ram region \"{region}\" ecc/parity code mapping is defined but no ECC or parity mappings exist"
                        );
                    }
                }

                if mapping.length == 0 {
                    println!(
                        "error: {name} ram region \"{region}\" defines \"{access:?}\" mapping has 0 length"
                    );
                }
            }
        }

        for (region, accesses) in file.flash.iter() {
            if accesses.is_empty() {
                println!("warn: {name} flash region \"{region}\" has no access mappings defined");
                continue;
            }

            if !accesses.keys().any(|&v| v != MemoryAccess::Code) {
                println!("warn: {name} flash region \"{region}\" has no non-code mappings defined");
            }

            for (&access, mapping) in accesses.iter() {
                if mapping.retention.is_some() {
                    println!(
                        "warn: {name} flash region \"{region}\" defines \"{access:?}\" mapping with retention. Flash is always retained"
                    );
                }

                if access == MemoryAccess::Code {
                    // If a ECC/parity code region is defined, an ECC or parity region must exist.
                    if !accesses.contains_key(&MemoryAccess::Ecc)
                        && !accesses.contains_key(&MemoryAccess::Parity)
                    {
                        println!(
                            "warn: {name} ram region \"{region}\" ecc/parity code mapping is defined but no ECC or parity mappings exist"
                        );
                    }
                }

                if mapping.length == 0 {
                    println!(
                        "error: {name} flash region \"{region}\" defines \"{access:?}\" mapping has 0 length"
                    );
                }
            }
        }
    }
}

fn warn_msp_missing_common_adc_channels(files: &Vec<(&PathBuf, ManualFile)>) {
    for (path, file) in files.iter() {
        let name = path.file_stem().unwrap().to_string_lossy();

        if !name.starts_with("mspm") {
            continue;
        }

        let Some(ref msp_data) = file.msp else {
            println!("warn: {name} has no msp section");
            continue;
        };

        // Supply and temp channels are universal.
        if msp_data.adc.temp_channel.is_empty() {
            println!("warn: {name} has no temp sensor ADC channels");
        }

        if msp_data.adc.supply_channel.is_empty() {
            println!("warn: {name} has no supply monitor ADC channels");
        }
    }
}

fn warn_missing_important_docs_and_validate_urls(files: &Vec<(&PathBuf, ManualFile)>) {
    static REGEX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"https://www\.ti\.com/lit/(gpn|pdf)/\w+").unwrap());

    for (path, file) in files.iter() {
        let name = path.file_stem().unwrap().to_string_lossy();
        let datasheet = file.docs.get(&DocType::Datasheet);
        let reference_manual = file.docs.get(&DocType::ReferenceManual);
        let errata = file.docs.get(&DocType::Errata);

        match datasheet {
            Some(url) => {
                if !REGEX.is_match(url) {
                    println!("warn: {} datasheet has malformed url", name);
                }
            }
            None => println!("warn: {} has no datasheet field", name),
        }

        match reference_manual {
            Some(url) => {
                if !REGEX.is_match(url) {
                    println!("warn: {} reference_manual has malformed url", name);
                }
            }
            None => println!("warn: {} has no reference_manual field", name),
        }

        match errata {
            Some(url) => {
                if !REGEX.is_match(url) {
                    println!("warn: {} errata has malformed url", name);
                }
            }
            None => println!("warn: {} has no errata field", name),
        }

        if let Some(url) = file.docs.get(&DocType::SafetyManual)
            && !REGEX.is_match(url)
        {
            println!("warn: {} safety_manual has malformed url", name);
        }
    }
}

fn write_docs(output_dir: &Path, files: &Vec<(&PathBuf, ManualFile)>) -> anyhow::Result<()> {
    files.par_iter().try_for_each(|(path, manual_file)| {
        let path_no_ext = path.with_extension("");
        let name = path_no_ext.file_stem().unwrap();
        let dest_dir = output_dir.join(name);

        fs::create_dir_all(&dest_dir)
            .with_context(|| format!("try create dir {}", dest_dir.display()))?;

        let docs_file = dest_dir.join("docs.json");
        let serialized =
            serde_json::to_string_pretty(&manual_file.docs).context("serializing data")?;
        fs::write(&docs_file, serialized)
            .with_context(|| format!("create file {}", docs_file.display()))?;

        Ok(())
    })
}

fn write_msp_rom_functions(
    data_dir: &Path,
    files: &Vec<(&PathBuf, ManualFile)>,
) -> anyhow::Result<()> {
    files.par_iter().try_for_each(|(path, manual_file)| {
        let path_no_ext = path.with_extension("");
        let name = path_no_ext.file_stem().unwrap();
        let dest_dir = data_dir.join(name);

        if !name.to_string_lossy().starts_with("msp") {
            return Ok(());
        }

        fs::create_dir_all(&dest_dir)
            .with_context(|| format!("try create dir {}", dest_dir.display()))?;

        let docs_file = dest_dir.join("rom_functions.json");

        if let Some(msp) = &manual_file.msp
            && !msp.rom_functions.is_empty()
        {
            let serialized =
                serde_json::to_string_pretty(&msp.rom_functions).context("serializing data")?;
            fs::write(&docs_file, serialized)
                .with_context(|| format!("create file {}", docs_file.display()))?;
        }

        Ok(())
    })
}

fn write_msp_errata(
    data_dir: &Path,
    files: &Vec<(&PathBuf, ManualFile)>,
    errata: &BTreeMap<String, Vec<String>>,
) -> anyhow::Result<()> {
    files.par_iter().try_for_each(|(path, manual_file)| {
        let path_no_ext = path.with_extension("");
        let name = path_no_ext.file_stem().unwrap();
        let dest_dir = data_dir.join(name);

        if !name.to_string_lossy().starts_with("msp") {
            return Ok(());
        }

        fs::create_dir_all(&dest_dir)
            .with_context(|| format!("try create dir {}", dest_dir.display()))?;

        let errata_file = dest_dir.join("errata.json");

        if let Some(errata_url) = manual_file.docs.get(&DocType::Errata)
            && let Some(document_id) = errata_url.strip_prefix("https://www.ti.com/lit/pdf/")
        {
            let document_id = document_id.to_lowercase();
            let Some(errata) = errata.get(&document_id) else {
                println!("errata with document id \"{document_id}\" in {name:?} does not exist");
                return Ok(());
            };

            let serialized = serde_json::to_string_pretty(errata).context("serializing data")?;
            fs::write(&errata_file, serialized)
                .with_context(|| format!("create file {}", errata_file.display()))?;
        }

        Ok(())
    })
}

fn write_all_errata(data_dir: &Path, errata: &BTreeMap<String, Vec<String>>) -> anyhow::Result<()> {
    let all_errata_file = data_dir.join("all_errata.json");
    let serialized = serde_json::to_string_pretty(&errata).context("serializing data")?;
    fs::write(&all_errata_file, serialized)
        .with_context(|| format!("create file {}", all_errata_file.display()))?;

    Ok(())
}

fn write_memory(output_dir: &Path, files: &Vec<(&PathBuf, ManualFile)>) -> anyhow::Result<()> {
    files.par_iter().try_for_each(|(path, manual_file)| {
        let path_no_ext = path.with_extension("");
        let name = path_no_ext.file_stem().unwrap();
        let dest_dir = output_dir.join(name);

        fs::create_dir_all(&dest_dir)
            .with_context(|| format!("try create dir {}", dest_dir.display()))?;

        let memory_file = dest_dir.join("memory.json");
        let memory = Memory {
            flash: manual_file.flash.clone(),
            ram: manual_file.ram.clone(),
        };
        let serialized = serde_json::to_string_pretty(&memory).context("serializing data")?;
        fs::write(&memory_file, serialized)
            .with_context(|| format!("create file {}", memory_file.display()))?;

        Ok(())
    })
}
