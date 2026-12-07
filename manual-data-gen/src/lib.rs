use std::{collections::BTreeMap, str::FromStr};

use serde::{Deserialize, Serialize};

/// The type of documentation
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocType {
    /// The datasheet.
    Datasheet,

    /// The reference manual.
    ReferenceManual,

    /// The errata.
    Errata,

    /// A functional safety manual.
    ///
    /// Not every device will have this documentation.
    SafetyManual,
}

impl FromStr for DocType {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "datasheet" => Ok(Self::Datasheet),
            "reference_manual" => Ok(Self::ReferenceManual),
            "errata" => Ok(Self::Errata),
            "safety_manual" => Ok(Self::SafetyManual),
            _ => Err("unknown doc type"),
        }
    }
}

/// Chip memory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Memory {
    /// Flash memory regions.
    ///
    /// The naming of flash regions should follow this form:
    /// - Flash for application should start with `BANK[n]`. e.g. `BANK0`, `BANK1`. Single bank chips should use `BANK0`.
    /// - Data flash should start with `DATA`. `DATA0` and `DATA1` can be used if multiple data banks exist.
    /// - MSPM0: the NONMAIN region is named NONMAIN.
    /// - MSPM33: name NONMAIN regions by index. e.g. `NONMAIN0`, `NONMAIN1`
    /// - MSPM0/33: the factory region shall be called `FACTORY`
    /// - MSPM33: Secure and Non-secure mirrors should be defined as separate regions a `_S` and `_NS` suffix
    ///   respectively. e.g. `BANK0_NS`, `BANK1_S`
    pub flash: BTreeMap<String, BTreeMap<MemoryAccess, MemoryMapping>>,

    /// RAM memory regions.
    ///
    /// The naming of RAM regions should follow this form:
    /// - RAM for application should start with `BANK[n]`. e.g. `BANK0`, `BANK1`. Single bank chips should use `BANK0`.
    /// - MSPM33: Secure and Non-secure mirrors should be defined as separate regions a `_S` and `_NS` suffix
    ///   respectively. e.g. `BANK0_NS`, `BANK2_S`
    pub ram: BTreeMap<String, BTreeMap<MemoryAccess, MemoryMapping>>,
}

/// A type of memory access a [`MemoryMapping`] could perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryAccess {
    /// ECC protected memory.
    Ecc,

    /// Parity checked memory.
    Parity,

    /// Memory not checked by ECC or parity.
    Unchecked,

    /// ECC/Parity check words.
    Code,
}

/// A memory mapping.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MemoryMapping {
    /// Start address of this mapping.
    pub start: u64,

    /// Length of this mapping in bytes.
    pub length: u64,

    /// Retention of this memory mapping.
    ///
    /// The meaning of this field is chip dependent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdcVrselOption {
    VddIntref,
    VddIntrefExtref,
}

impl FromStr for AdcVrselOption {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "vdd_intref" => Ok(Self::VddIntref),
            "vdd_intref_extref" => Ok(Self::VddIntrefExtref),
            _ => Err("unknown adc vrsel option"),
        }
    }
}
