// SPDX-License-Identifier: MPL-2.0

<<<<<<< HEAD
//! PCI bus
||||||| 419483529
//! The PCI bus in the device model.
//!
//! [`PciBus`] uses [`PciCommonDevice`] as its device payload.
//! Drivers registered on this bus must provide a slice of [`PciMatch`] rules for device matching.
//! The bus exposes read-only `vendor`, `device`, `class`, and `revision` sysfs attributes on each [`PciDevice`].
=======
//! The PCI bus in the device model.
//!
//! [`PciBus`] uses [`PciCommonDevice`] as its device payload.
//! Drivers registered on this bus must provide a slice of [`PciMatch`] rules for device matching.
//! The bus exposes read-only `vendor`, `device`, `class`, and `revision` sysfs attributes on each [`PciDevice`].
//! Its uevent environment includes `PCI_CLASS`, `PCI_ID`, and `PCI_SLOT_NAME`.
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use core::fmt::Debug;

<<<<<<< HEAD
use ostd::{bus::BusProbeError, debug, error};
||||||| 419483529
use aster_device::{
    bus::{Bus, BusDevice},
    common::Attr,
};
use ostd::Result;
=======
use aster_device::{
    bus::{Bus, BusDevice},
    common::Attr,
    uevent::UeventVars,
};
use ostd::Result;
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e

use super::{PciCommonDevice, device_info::PciDeviceId};

/// A trait that represents PCI devices.
pub trait PciDevice: Sync + Send + Debug {
    /// Returns the device ID.
    fn device_id(&self) -> PciDeviceId;
}

/// A trait that represents PCI device drivers.
///
/// The PCI bus will pass the device through the `probe` function when a new device is registered.
pub trait PciDriver: Sync + Send + Debug {
    /// Probes an unclaimed PCI device.
    ///
    /// If the driver matches and succeeds in initializing the unclaimed device,
    /// then the driver will return an claimed instance of the device,
    /// signaling that the PCI device is now ready to work.
    ///
    /// Once a device is matched and claimed by a driver,
    /// it won't be fed to another driver for probing.
    #[expect(clippy::result_large_err)]
    fn probe(
        &self,
        device: PciCommonDevice,
    ) -> Result<Arc<dyn PciDevice>, (BusProbeError, PciCommonDevice)>;
}

/// The PCI bus used to register PCI devices.
///
/// If a component wishes to drive a PCI device, it needs to provide the following:
/// 1. The structure that implements the [`PciDevice`] trait.
/// 2. A [`PciDriver`] instance.
pub struct PciBus {
    common_devices: VecDeque<PciCommonDevice>,
    devices: Vec<Arc<dyn PciDevice>>,
    drivers: Vec<Arc<dyn PciDriver>>,
}

impl PciBus {
    /// Registers a PCI driver to the PCI bus.
    pub fn register_driver(&mut self, driver: Arc<dyn PciDriver>) {
        debug!("Register PCI driver: {:#x?}", driver);
        let length = self.common_devices.len();
        for _ in (0..length).rev() {
            let common_device = self.common_devices.pop_front().unwrap();
            let device_id = *common_device.device_id();
            let device = match driver.probe(common_device) {
                Ok(device) => {
                    debug_assert!(device_id == device.device_id());
                    self.devices.push(device);
                    continue;
                }
                Err((err, common_device)) => {
                    if err != BusProbeError::DeviceNotMatch {
                        error!("device construction failed, reason: {:?}", err);
                    }
                    debug_assert!(device_id == *common_device.device_id());
                    common_device
                }
            };
            self.common_devices.push_back(device);
        }
        self.drivers.push(driver);
    }

    pub(super) fn register_common_device(&mut self, mut common_device: PciCommonDevice) {
        debug!("found common device: {:#x?}", common_device);
        let device_id = *common_device.device_id();
        for driver in self.drivers.iter() {
            common_device = match driver.probe(common_device) {
                Ok(device) => {
                    debug_assert!(device_id == device.device_id());
                    self.devices.push(device);
                    return;
                }
                Err((err, common_device)) => {
                    if err != BusProbeError::DeviceNotMatch {
                        error!("device construction failed, reason: {:?}", err);
                    }
                    debug_assert!(device_id == *common_device.device_id());
                    common_device
                }
            };
        }
        self.common_devices.push_back(common_device);
    }

    pub(super) const fn new() -> Self {
        Self {
            common_devices: VecDeque::new(),
            devices: Vec::new(),
            drivers: Vec::new(),
        }
    }

    fn append_uevent_vars(
        &self,
        dev: &PciDevice,
        vars: &mut UeventVars,
    ) -> aster_device::common::Result<()> {
        // Match Linux's PCI uevent formatting for these variables:
        // <https://elixir.bootlin.com/linux/v6.16/source/drivers/pci/pci-driver.c#L1549>.
        // Omit `PCI_SUBSYS_ID` and `MODALIAS`
        // because the PCI device model does not yet track subsystem IDs.

        let id = dev.device_id();
        let class =
            (u32::from(id.class) << 16) | (u32::from(id.subclass) << 8) | u32::from(id.prog_if);
        let location = dev.location();

        vars.add("PCI_CLASS", format_args!("{class:04X}"))?;
        vars.add(
            "PCI_ID",
            format_args!("{:04X}:{:04X}", id.vendor_id, id.device_id),
        )?;
        vars.add(
            "PCI_SLOT_NAME",
            format_args!(
                "0000:{:02x}:{:02x}.{}",
                location.bus, location.device, location.function
            ),
        )?;

        Ok(())
    }
}
