// SPDX-License-Identifier: MPL-2.0

use alloc::{sync::Arc, vec::Vec};

<<<<<<< HEAD
use aster_pci::{
    PciDeviceId,
    bus::{PciDevice, PciDriver},
    common_device::PciCommonDevice,
||||||| 419483529
use aster_device::{
    bus::Driver,
    common::{Attr, Error, Result},
=======
use aster_device::{
    bus::Driver,
    common::{Attr, Result},
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e
};
use ostd::{bus::BusProbeError, sync::SpinLock};

use super::transport::NvmePciTransport;

#[derive(Debug)]
struct NvmePciDevice {
    device_id: PciDeviceId,
}

impl NvmePciDevice {
    fn new(device_id: PciDeviceId) -> Self {
        Self { device_id }
    }
}

impl PciDevice for NvmePciDevice {
    fn device_id(&self) -> PciDeviceId {
        self.device_id
    }
}

#[derive(Debug)]
pub(crate) struct NvmePciDriver {
    devices: SpinLock<Vec<NvmePciTransport>>,
}

impl NvmePciDriver {
    pub(crate) fn pop_device_transport(&self) -> Option<NvmePciTransport> {
        self.devices.lock().pop()
    }

    pub(super) fn new() -> Self {
        NvmePciDriver {
            devices: SpinLock::new(Vec::new()),
        }
    }
}

impl PciDriver for NvmePciDriver {
    fn probe(
        &self,
        device: PciCommonDevice,
    ) -> Result<Arc<dyn PciDevice>, (BusProbeError, PciCommonDevice)> {
        const NVME_DEVICE_CLASS: u8 = 0x01;
        const NVME_DEVICE_SUBCLASS: u8 = 0x08;
        const NVME_DEVICE_PROG_IF: u8 = 0x02;

        if device.device_id().class != NVME_DEVICE_CLASS
            || device.device_id().subclass != NVME_DEVICE_SUBCLASS
            || device.device_id().prog_if != NVME_DEVICE_PROG_IF
        {
            return Err((BusProbeError::DeviceNotMatch, device));
        }

<<<<<<< HEAD
        let device_id = *device.device_id();
        let transport = NvmePciTransport::new(device)?;
||||||| 419483529
    fn on_probe(&self, device: &Arc<PciDevice>) -> Result<()> {
        let transport = NvmePciTransport::new(device.clone()).map_err(|_| Error::ProbeFailed)?;
        super::push_device_transport(transport);
        Ok(())
    }
=======
    fn on_probe(&self, device: &Arc<PciDevice>) -> Result<()> {
        let transport = NvmePciTransport::new(device.clone())?;
        super::push_device_transport(transport);
        Ok(())
    }
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e

        self.devices.lock().push(transport);

        Ok(Arc::new(NvmePciDevice::new(device_id)))
    }
}
