use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CpuType {
    /// Cortex-M0+
    Cm0p,

    /// Cortex-M33
    Cm33,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuInfo {
    /// CPU type.
    pub cpu_type: CpuType,

    /// Number of NVIC priority bits.
    pub nvic_prio_bits: u8,

    /// Does the CPU have a MPU?
    pub has_mpu: bool,

    /// Does the CPU have a FPU?
    pub has_fpu: bool,

    /// Does the CPU have a DSP?
    pub has_dsp: bool,

    /// Does the CPU have a VTOR?
    pub has_vtor: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dma {
    /// DMA instances and the channels provided by the DMA.
    ///
    /// The index in the instance array is the channel number.
    pub instances: BTreeMap<String, Vec<DmaChannel>>,

    /// DMA triggers implemented on this chip.
    pub dma_triggers: Vec<DmaTrigger>,

    /// Do the DMA instances support 128-bit transfers?
    pub supports_128_bit_transfers: bool,

    /// Do the DMA instances support stride.
    pub supports_stride: bool,
}

/// Information about a DMA channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DmaChannel {
    pub name: String,

    /// Is this a full channel?
    pub full: bool,
}

/// Information about a DMA trigger.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DmaTrigger {
    /// The DMA instance this trigger belongs to.
    pub instance: String,

    /// The peripheral this trigger is associated with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peripheral: Option<String>,

    /// The name of the trigger.
    pub signal: String,

    /// The number of this trigger.
    pub number: u8,
}
