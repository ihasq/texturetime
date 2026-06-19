#![deny(unsafe_op_in_unsafe_fn)]
#![deny(clippy::undocumented_unsafe_blocks)]
//! wgpu 29 adapter boundary for texturetime.
//!
//! This crate owns references to the wgpu 29 / wgpu-hal 29 type universe. Phase
//! 3 may probe `Device::as_hal`, but it does not create native textures or wrap
//! HAL resources.

use texturetime_core::{
    capabilities_for_backend, BackendKind, TextureTimeCapabilities, TextureTimeError, WgpuAdapter,
};

/// Result of probing access to the internal wgpu-hal device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HalAccessReport {
    /// Backend that was probed.
    pub backend: BackendKind,
    /// Whether a matching HAL device guard was reachable.
    pub available: bool,
}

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

    /// Probes whether this adapter can reach the matching internal HAL device.
    ///
    /// This does not store the HAL guard and does not imply that texture sharing
    /// is implemented.
    pub fn probe_hal_access(&self) -> Result<HalAccessReport, TextureTimeError> {
        let available = match self.backend_kind {
            BackendKind::Vulkan => self.probe_vulkan_hal_device(),
            BackendKind::Metal => self.probe_metal_hal_device(),
            BackendKind::Dx12 => self.probe_dx12_hal_device(),
            BackendKind::Unknown => {
                return Err(TextureTimeError::HalAccessUnavailable {
                    backend: self.backend_kind,
                });
            }
            _ => {
                return Err(TextureTimeError::HalAccessUnavailable {
                    backend: self.backend_kind,
                });
            }
        };

        Ok(HalAccessReport {
            backend: self.backend_kind,
            available,
        })
    }

    fn probe_vulkan_hal_device(&self) -> bool {
        // SAFETY: This Phase 3 probe only asks wgpu for a temporary guard to
        // the Vulkan HAL device for this exact `wgpu::Device`. The guard is not
        // stored, no HAL methods are called, and no resource is destroyed or
        // wrapped. Dropping the guard immediately preserves wgpu's ownership.
        unsafe { self.device.as_hal::<wgpu::hal::api::Vulkan>() }.is_some()
    }

    fn probe_metal_hal_device(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            // SAFETY: This Phase 3 probe only asks wgpu for a temporary guard
            // to the Metal HAL device for this exact `wgpu::Device`. The guard
            // is not stored, no HAL methods are called, and no resource is
            // destroyed or wrapped. Dropping the guard immediately preserves
            // wgpu's ownership.
            unsafe { self.device.as_hal::<wgpu::hal::api::Metal>() }.is_some()
        }

        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            false
        }
    }

    fn probe_dx12_hal_device(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: This Phase 3 probe only asks wgpu for a temporary guard
            // to the DX12 HAL device for this exact `wgpu::Device`. The guard
            // is not stored, no HAL methods are called, and no resource is
            // destroyed or wrapped. Dropping the guard immediately preserves
            // wgpu's ownership.
            unsafe { self.device.as_hal::<wgpu::hal::api::Dx12>() }.is_some()
        }

        #[cfg(not(target_os = "windows"))]
        {
            false
        }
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

    #[test]
    fn browser_webgpu_and_noop_map_to_unknown() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::BrowserWebGpu)),
            BackendKind::Unknown
        );
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Noop)),
            BackendKind::Unknown
        );
    }

    #[test]
    fn non_native_wgpu_backends_have_no_interop_plan() {
        for backend in [
            wgpu::Backend::Gl,
            wgpu::Backend::BrowserWebGpu,
            wgpu::Backend::Noop,
        ] {
            let kind = detect_backend_kind(&adapter_info(backend));
            let error = texturetime_core::plan_interop(kind, texturetime_core::PlatformKind::Linux)
                .unwrap_err();

            assert!(matches!(
                error,
                TextureTimeError::InteropPlanUnavailable {
                    backend: BackendKind::Unknown,
                    ..
                }
            ));
        }
    }
}
