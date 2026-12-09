# msp-metapac

This is a [Peripheral Access Crate](https://rust-embedded.github.io/book/start/registers.html) for Texas Instruments MSPM0/33 microcontrollers.

This crate has been automatically generated based on data in the [`ti-mcu-data` project](https://github.com/ti-mcu-rs/ti-mcu-data), and is used for the [`embassy-msp`](github.com/embassy-rs/embassy/) Rust Hardware Abstraction Layer (HAL) for the MSPM0/33 microcontrollers.

## Metadata

This PAC additionally exports "metadata" about the chips. To use it, enable the `metadata` feature and access it at `msp_metapac::METADATA`. It is intended to be consumed from `build.rs` scripts or code-generation tools running on PCs, not from the firmware itself.

The metadata includes the following info:

- Memory maps for RAM, flash.
- Interrupts
- GPIO Pin Function mappings

## Supported chips

This PAC aims to support all MSPM0/33 chip families:

- MSPM0C110X
- MSPM0G110X
- MSPM0G150X
- MSPM0G151X
- MSPM0G310X
- MSPM0G350X
- MSPM0G351X
- MSPM0L110X
- MSPM0L122X
- MSPM0L130X
- MSPM0L134X
- MSPM0L222X
- MSPS003
