#![forbid(unsafe_code)]
//! wgpu 29 adapter boundary for texturetime.
//!
//! This crate owns references to the wgpu 29 / wgpu-hal 29 type universe. Phase
//! 2 does not call `Device::as_hal`, does not call `create_texture_from_hal`,
//! and does not create native textures.

use texturetime_core::{
    capabilities_for_backend, BackendKind, TextureTimeCapabilities, WgpuAdapter,
};

/// Adapter wrapper for a wgpu 29 device.
#[derive(Debug, Clone, Copy)]
pub struct Wgpu29Adapter<'a> {
    device: &'a wgpu::Device,
    backend_kind: BackendKind,
}

impl<'a> Wgpu29Adapter<'a> {
    /// Creates an adapter boundary from a wgpu 29 device.
    ///
    /// The backend is `Unknown` until adapter information is supplied.
    pub fn new(device: &'a wgpu::Device) -> Self {
        Self {
            device,
            backend_kind: BackendKind::Unknown,
        }
    }

    /// Creates an adapter boundary from a wgpu 29 device and adapter info.
    pub fn with_adapter_info(device: &'a wgpu::Device, adapter_info: &wgpu::AdapterInfo) -> Self {
        Self {
            device,
            backend_kind: detect_backend_kind(adapter_info),
        }
    }

    /// Returns the borrowed wgpu 29 device.
    pub fn device(&self) -> &'a wgpu::Device {
        self.device
    }
}

impl WgpuAdapter for Wgpu29Adapter<'_> {
    type Device = wgpu::Device;
    type Texture = wgpu::Texture;

    fn backend_kind(&self) -> BackendKind {
        self.backend_kind
    }

    fn capabilities(&self) -> TextureTimeCapabilities {
        capabilities_for_backend(self.backend_kind)
    }
}

/// Converts a wgpu 29 adapter's backend into texturetime's backend kind.
pub fn detect_backend_kind(adapter_info: &wgpu::AdapterInfo) -> BackendKind {
    backend_kind_from_wgpu(adapter_info.backend)
}

/// Converts a wgpu 29 backend enum into texturetime's backend kind.
pub fn backend_kind_from_wgpu(backend: wgpu::Backend) -> BackendKind {
    match backend {
        wgpu::Backend::Vulkan => BackendKind::Vulkan,
        wgpu::Backend::Metal => BackendKind::Metal,
        wgpu::Backend::Dx12 => BackendKind::Dx12,
        wgpu::Backend::Noop | wgpu::Backend::Gl | wgpu::Backend::BrowserWebGpu => {
            BackendKind::Unknown
        }
    }
}

/// Returns whether a wgpu 29 adapter is in texturetime's backend support plan.
pub fn adapter_backend_is_planned(adapter_info: &wgpu::AdapterInfo) -> bool {
    texturetime_core::supports_backend(detect_backend_kind(adapter_info))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter_info(backend: wgpu::Backend) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "test adapter".to_owned(),
            vendor: 0,
            device: 0,
            device_type: wgpu::DeviceType::Other,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend,
            subgroup_min_size: wgpu::MINIMUM_SUBGROUP_MIN_SIZE,
            subgroup_max_size: wgpu::MAXIMUM_SUBGROUP_MAX_SIZE,
            transient_saves_memory: false,
        }
    }

    #[test]
    fn vulkan_maps_to_texturetime_vulkan() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Vulkan)),
            BackendKind::Vulkan
        );
    }

    #[test]
    fn metal_maps_to_texturetime_metal() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Metal)),
            BackendKind::Metal
        );
    }

    #[test]
    fn dx12_maps_to_texturetime_dx12() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Dx12)),
            BackendKind::Dx12
        );
    }

    #[test]
    fn gl_maps_to_unknown() {
        let info = adapter_info(wgpu::Backend::Gl);

        assert_eq!(detect_backend_kind(&info), BackendKind::Unknown);
        assert!(!adapter_backend_is_planned(&info));
    }
}
