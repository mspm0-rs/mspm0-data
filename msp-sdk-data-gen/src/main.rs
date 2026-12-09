use std::{collections::BTreeMap, fs, path::PathBuf, sync::LazyLock};

use anyhow::{Context, anyhow, bail};
use msp_sdk_data_gen::{Dma, DmaChannel, DmaTrigger};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use regex::{Match, Regex};
use sysconfig_data_gen::Info;

fn main() -> anyhow::Result<()> {
    let output = PathBuf::from("build/data2");

    let m0 = glob::glob("sources/mspm0-sdk/source/ti/devices/msp/m0p/mspm0*.h")?;
    let m33 = glob::glob("sources/mspm33-sdk/source/ti/devices/msp/m33/mspm33*.h")?;

    let mut family_header_paths = Vec::new();

    for f in m0.chain(m33).flatten() {
        let family_name = f
            .file_name()
            .context("chip family header file has no name before extension")?
            .to_string_lossy()
            .replace(".h", "")
            .to_lowercase();

        family_header_paths.push((family_name, f));
    }

    let family_headers = family_header_paths
        .par_iter()
        .map(|(family, path)| {
            let f =
                fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()));
            (family, f)
        })
        .collect::<Vec<(&String, anyhow::Result<String>)>>();

    if family_headers.iter().any(|(_, result)| result.is_err()) {
        println!("Error reading header files:");

        for (family, result) in family_headers.into_iter() {
            if let Err(err) = result {
                println!("For {}: {}", family, err);
            }
        }

        bail!("Error reading headers (see above)");
    }

    // Remove error type
    let family_headers = family_headers
        .into_iter()
        .map(|(family, result)| (family, result.unwrap()))
        .collect::<Vec<_>>();

    let header_data = family_headers
        .par_iter()
        .map(|(family, header)| parse_header_data(family, header))
        .collect::<Vec<_>>();

    if header_data.iter().any(|(_, result)| result.is_err()) {
        println!("Error parsing header files:");

        for (family, result) in header_data.into_iter() {
            if let Err(err) = result {
                println!("For {}: {}", family, err);
            }
        }

        bail!("Error parsing headers (see above)");
    }

    // Remove error type.
    let header_data = header_data
        .into_iter()
        .map(|(family, result)| (family, result.unwrap()))
        .collect::<Vec<_>>();

    let all_chips_path = output.join("all_chips.json");

    // Generate code
    if !fs::exists(&all_chips_path).context("checking if all_chips.json exists")? {
        bail!("all_chips.json does not exist. help: run sysconfig-data-gen")
    }

    let all_chips_reader = fs::File::open(&all_chips_path).context("open all_chips.json")?;
    let chips = serde_json::from_reader::<_, Vec<Info>>(all_chips_reader)?;

    for (family, header) in header_data.iter() {
        for info in chips.iter() {
            if &info.family == family {
                let dma_chip_path = output
                    .join(info.device_name.to_lowercase())
                    .join("dma.json");

                let dma_content = serde_json::to_string_pretty(&header.dma)?;
                fs::write(&dma_chip_path, dma_content)
                    .with_context(|| format!("writing {}", dma_chip_path.display()))?;
            }
        }
    }

    Ok(())
}

struct HeaderData {
    dma: Dma,
}

/// Technically this will match `#define DMA_CH_0_TRIG (0)`, but the caller should filter out the internal DMA triggers.
static DMA_TRIGGER_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#define DMA((?<dma_instance>\d)?)_(?<peri_maybe_signal>\w+)_TRIG((?<trigger_num>\d+)?)\s+\((?<trigger>\d+)\)").unwrap()
});

static DMA_INTERNAL_CHANNEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"CH_\d+").unwrap());

static DMA_U128_SUPPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#define\s+DMA_SYS_MMR_LLONG\s+\(1\)").unwrap());
static DMA_STRIDE_SUPPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#define\s+DMA_SYS_MMR_STRIDE\s+\(1\)").unwrap());
static DMA_CHANNEL_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#define DMA(?<instance>\d+)?_SYS_N_DMA_CHANNEL\s+\((?<count>\d+)\)").unwrap()
});
static DMA_FULL_CHANNEL_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#define DMA(?<instance>\d+)?_SYS_N_DMA_FULL_CHANNEL\s+\((?<count>\d+)\)").unwrap()
});

fn parse_header_data<'a>(family: &'a str, header: &str) -> (&'a str, anyhow::Result<HeaderData>) {
    let mut instances = BTreeMap::new();
    let mut dma_triggers = Vec::new();
    let dma_trigger_captures = DMA_TRIGGER_PATTERN.captures_iter(header);

    for capture in dma_trigger_captures {
        let dma_instance = capture.name("dma_instance").as_ref().map(Match::as_str);
        // peri_maybe_signal would always match or not be captured at all.
        let peri_maybe_signal = &capture["peri_maybe_signal"];
        let trigger_num = capture.name("trigger_num").as_ref().map(Match::as_str);
        // trigger would always match or not be captured at all.
        let trigger = &capture["trigger"];

        // Skip internal signals.
        if DMA_INTERNAL_CHANNEL.is_match(peri_maybe_signal) {
            continue;
        }

        let instance = format!("DMA{}", dma_instance.unwrap_or_default());
        let (peripheral, signal) =
            peri_from_peri_maybe_signal(&instance, peri_maybe_signal, trigger_num);

        let number = match trigger.parse() {
            Ok(n) => n,
            Err(e) => {
                return (
                    family,
                    Err(anyhow!("{family}: failed to parse trigger number for: {e}")),
                );
            }
        };

        let trigger = DmaTrigger {
            instance,
            peripheral,
            signal,
            number,
        };

        dma_triggers.push(trigger);
    }

    let supports_128_bit_transfers = DMA_U128_SUPPORT.is_match(header);
    // C321x does not contain the DMA stride define but does support it.
    let supports_stride = DMA_STRIDE_SUPPORT.is_match(header) || family == "mspm33c321x";

    for capture in DMA_CHANNEL_COUNT.captures_iter(header) {
        let instance = capture
            .name("instance")
            .as_ref()
            .map(Match::as_str)
            .unwrap_or_default();

        // Multi-DMA chips need to be excluded...
        if is_multiple_dma_family(family) && instance.is_empty() {
            continue;
        }

        let count = &capture["count"];
        let count = match count.parse::<u8>() {
            Ok(c) => c,
            Err(err) => {
                return (
                    family,
                    Err(anyhow!(
                        "DMA{instance}_SYS_N_DMA_CHANNEL is not defined to a number: {err}"
                    )),
                );
            }
        };

        instances
            .entry(format!("DMA{instance}"))
            .or_insert_with(|| {
                let mut channels = Vec::with_capacity(count as usize);

                for index in 0..count as usize {
                    channels.push(DmaChannel {
                        name: format!("DMA{instance}_CH{index}"),
                        full: false,
                    });
                }

                channels
            });
    }

    // Turn lower number channels into full channels if any are defineed.
    for capture in DMA_FULL_CHANNEL_COUNT.captures_iter(header) {
        let instance = capture
            .name("instance")
            .as_ref()
            .map(Match::as_str)
            .unwrap_or_default();

        // Multi-DMA chips need to be excluded...
        if is_multiple_dma_family(family) && instance.is_empty() {
            continue;
        }

        let count = &capture["count"];
        let count = match count.parse::<u8>() {
            Ok(c) => c,
            Err(err) => {
                return (
                    family,
                    Err(anyhow!(
                        "DMA{instance}_SYS_N_DMA_FULL_CHANNEL is not defined to a number: {err}"
                    )),
                );
            }
        };

        let instance = match instances
            .get_mut(&format!("DMA{instance}"))
            .with_context(|| {
                format!(
                    "DMA{instance}_SYS_N_DMA_FULL_CHANNEL is defined but not DMA_SYS_N_DMA_CHANNEL"
                )
            }) {
            Ok(i) => i,
            Err(err) => return (family, Err(err)),
        };

        instance
            .iter_mut()
            .take(count as usize)
            .for_each(|c| c.full = true);
    }

    let dma = Dma {
        instances,
        dma_triggers,
        supports_128_bit_transfers,
        supports_stride,
    };

    (family, Ok(HeaderData { dma }))
}

fn is_multiple_dma_family(family: &str) -> bool {
    family == "mspm33c321x"
}

static UNICOMM_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"UC(?<instance>\d+)(_(?<sub_instance>\d+))?_(?<signal>\w+)").unwrap()
});

fn peri_from_peri_maybe_signal(
    dma_instance: &str,
    peri_maybe_signal: &str,
    trigger_num: Option<&str>,
) -> (Option<String>, String) {
    if peri_maybe_signal == "SOFTWARE" || peri_maybe_signal.starts_with("GENERIC_SUB") {
        return (
            Some(String::from(dma_instance)),
            String::from(peri_maybe_signal),
        );
    }

    if let Some(capture) = UNICOMM_PATTERN.captures(peri_maybe_signal) {
        let uc_instance = &capture["instance"];
        let uc_subinstance = capture.name("sub_instance").as_ref().map(Match::as_str);
        let mut signal = &capture["signal"];

        let peripheral = match uc_subinstance {
            Some(sub) => format!("UC{uc_instance}_{sub}"),
            None => format!("UC{uc_instance}"),
        };

        // G120x has a _BD suffix.
        if signal.ends_with("_BD") {
            signal = signal.strip_suffix("_BD").unwrap();
        }

        return (Some(peripheral), String::from(signal));
    }

    if peri_maybe_signal.starts_with("ADC") {
        // HSADC from MSPM33
        if let Some(trigger_num) = trigger_num {
            return (
                Some(String::from(peri_maybe_signal)),
                format!("TRIG{}", trigger_num),
            );
        } else {
            let instance = peri_maybe_signal.strip_suffix("_EVT_GEN_BD").unwrap();
            return (Some(String::from(instance)), String::from("EVT_GEN"));
        }
    }

    if peri_maybe_signal.starts_with("SHAW") {
        return (Some(String::from("SHAW")), String::from("REQ"));
    }

    if peri_maybe_signal.starts_with("DAC0_EVT_BD") {
        return (Some(String::from("DAC0")), String::from("EVT"));
    }

    // Generic handling
    if let Some((peri, signal)) = peri_maybe_signal.split_once('_') {
        return (Some(String::from(peri)), String::from(signal));
    }

    unreachable!("unhandled case: {peri_maybe_signal}");
}

#[cfg(test)]
mod tests {
    use crate::DMA_TRIGGER_PATTERN;

    #[test]
    fn software_dma_no_instance() {
        let mut matches = DMA_TRIGGER_PATTERN.captures_iter("#define DMA_SOFTWARE_TRIG       (0)");
        let r#match = matches.next().unwrap();

        assert_eq!(r#match.name("dma_instance"), None);

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "SOFTWARE");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "0");
    }

    #[test]
    fn software_dma0() {
        let mut matches = DMA_TRIGGER_PATTERN.captures_iter("#define DMA0_SOFTWARE_TRIG       (0)");
        let r#match = matches.next().unwrap();

        let dma_instance = r#match.name("dma_instance").unwrap();
        assert_eq!(dma_instance.as_str(), "0");

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "SOFTWARE");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "0");
    }

    #[test]
    fn software_dma1() {
        let mut matches = DMA_TRIGGER_PATTERN.captures_iter("#define DMA1_SOFTWARE_TRIG       (0)");
        let r#match = matches.next().unwrap();

        let dma_instance = r#match.name("dma_instance").unwrap();
        assert_eq!(dma_instance.as_str(), "1");

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "SOFTWARE");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "0");
    }

    #[test]
    fn trig_number() {
        let mut matches =
            DMA_TRIGGER_PATTERN.captures_iter("#define DMA0_ADC1_TRIG4          (12)");
        let r#match = matches.next().unwrap();

        let dma_instance = r#match.name("dma_instance").unwrap();
        assert_eq!(dma_instance.as_str(), "0");

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "ADC1");

        let trigger_num = r#match.name("trigger_num").unwrap();
        assert_eq!(trigger_num.as_str(), "4");

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "12");
    }

    #[test]
    fn unicomm_example() {
        let mut matches =
            DMA_TRIGGER_PATTERN.captures_iter("#define DMA0_UC15_1_RX_TRIG         (29)");
        let r#match = matches.next().unwrap();

        let dma_instance = r#match.name("dma_instance").unwrap();
        assert_eq!(dma_instance.as_str(), "0");

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "UC15_1_RX");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "29");
    }

    #[test]
    fn c110x_adc_evt_gen_bd_trig() {
        let mut matches = DMA_TRIGGER_PATTERN
            .captures_iter("#define DMA_ADC0_EVT_GEN_BD_TRIG                      (3)");
        let r#match = matches.next().unwrap();

        assert_eq!(r#match.name("dma_instance"), None);

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "ADC0_EVT_GEN_BD");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "3");
    }

    #[test]
    fn generic_sub0() {
        let mut matches = DMA_TRIGGER_PATTERN.captures_iter("#define DMA0_GENERIC_SUB0_TRIG   (1)");
        let r#match = matches.next().unwrap();

        let dma_instance = r#match.name("dma_instance").unwrap();
        assert_eq!(dma_instance.as_str(), "0");

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "GENERIC_SUB0");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "1");
    }

    #[test]
    fn aes_aes() {
        let mut matches = DMA_TRIGGER_PATTERN
            .captures_iter("#define DMA_AES_AES_2_TRIG                            (5)");
        let r#match = matches.next().unwrap();

        assert_eq!(r#match.name("dma_instance"), None);

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "AES_AES_2");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "5");
    }

    #[test]
    fn aesadv() {
        let mut matches = DMA_TRIGGER_PATTERN
            .captures_iter("#define DMA_AESADV_AES_1_TRIG                         (4)");
        let r#match = matches.next().unwrap();

        assert_eq!(r#match.name("dma_instance"), None);

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "AESADV_AES_1");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "4");
    }

    #[test]
    fn usbfs() {
        let mut matches = DMA_TRIGGER_PATTERN
            .captures_iter("#define DMA_USBFS0_EVT_3_TRIG                         (18)");
        let r#match = matches.next().unwrap();

        assert_eq!(r#match.name("dma_instance"), None);

        let peri_maybe_signal = r#match.name("peri_maybe_signal").unwrap();
        assert_eq!(peri_maybe_signal.as_str(), "USBFS0_EVT_3");

        assert_eq!(r#match.name("trigger_num"), None);

        let trigger = r#match.name("trigger").unwrap();
        assert_eq!(trigger.as_str(), "18");
    }
}
