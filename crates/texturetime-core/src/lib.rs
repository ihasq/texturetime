#![forbid(unsafe_code)]
//! Pure type definitions for texturetime.
//!
//! This crate contains no native handles, GL function pointers, or wgpu-hal
//! values. It defines the shared descriptor, error, backend, format, usage, and
//! capability types used by the public facade.
//!
//! GPU blits may still happen when producers populate shared targets; CPU
//! readback does not.

use core::fmt;

/// wgpu backends considered by texturetime.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendKind {
    /// Vulkan backend.
    Vulkan,
    /// Metal backend.
    Metal,
    /// Direct3D 12 backend.
    Dx12,
    /// Unknown or unsupported backend.
    Unknown,
}

/// Operating system family used for interop planning.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformKind {
    /// Microsoft Windows.
    Windows,
    /// Apple macOS.
    MacOS,
    /// Apple iOS.
    IOS,
    /// Linux.
    Linux,
    /// Android.
    Android,
    /// Unknown or unsupported platform.
    Unknown,
}

/// Returns the platform represented by the current compilation target.
pub const fn current_platform_kind() -> PlatformKind {
    if cfg!(target_os = "windows") {
        PlatformKind::Windows
    } else if cfg!(target_os = "macos") {
        PlatformKind::MacOS
    } else if cfg!(target_os = "ios") {
        PlatformKind::IOS
    } else if cfg!(target_os = "linux") {
        PlatformKind::Linux
    } else if cfg!(target_os = "android") {
        PlatformKind::Android
    } else {
        PlatformKind::Unknown
    }
}

/// Planned backend-specific interop paths.
///
/// Phase 1 uses this only for capability reporting shape. It does not perform
/// native interop.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteropPath {
    /// Vulkan external memory file descriptor path.
    VulkanExternalMemoryFd,
    /// Metal IOSurface path.
    MetalIoSurface,
    /// Direct3D shared handle path for DX12/D3D11 interop.
    Dx12D3D11SharedHandle,
}

/// Planned backend/platform interop path.
///
/// This is only a plan. It does not mean resource sharing has been implemented
/// or that runtime platform extensions have been probed.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteropPlan {
    /// wgpu backend family.
    pub backend: BackendKind,
    /// Platform family.
    pub platform: PlatformKind,
    /// Planned resource-sharing path.
    pub path: InteropPath,
    /// Whether this path is expected to need a producer-side GPU blit.
    pub requires_gpu_blit: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl InteropPlan {
    /// Creates an interop plan while preserving the no-CPU-fallback contract.
    pub const fn new(
        backend: BackendKind,
        platform: PlatformKind,
        path: InteropPath,
        requires_gpu_blit: bool,
    ) -> Self {
        Self {
            backend,
            platform,
            path,
            requires_gpu_blit,
            supports_cpu_fallback: false,
        }
    }
}

/// Returns whether a backend is in texturetime's native backend support plan.
///
/// Unsupported environments are expected to fail explicitly instead of falling
/// back to CPU readback.
pub const fn supports_backend(kind: BackendKind) -> bool {
    match kind {
        BackendKind::Vulkan | BackendKind::Metal | BackendKind::Dx12 => true,
        BackendKind::Unknown => false,
    }
}

/// Returns the planned interop path for a backend.
///
/// Phase 2 still uses this only for capability reporting; no native interop is
/// performed here.
pub const fn planned_interop_path(kind: BackendKind) -> Option<InteropPath> {
    match kind {
        BackendKind::Vulkan => Some(InteropPath::VulkanExternalMemoryFd),
        BackendKind::Metal => Some(InteropPath::MetalIoSurface),
        BackendKind::Dx12 => Some(InteropPath::Dx12D3D11SharedHandle),
        BackendKind::Unknown => None,
    }
}

/// Selects the planned interop path for a backend/platform pair.
///
/// This performs no runtime extension probing and does not allocate or import
/// any native resource.
pub fn plan_interop(
    backend: BackendKind,
    platform: PlatformKind,
) -> Result<InteropPlan, TextureTimeError> {
    match (backend, platform) {
        (BackendKind::Dx12, PlatformKind::Windows) => Ok(InteropPlan::new(
            backend,
            platform,
            InteropPath::Dx12D3D11SharedHandle,
            false,
        )),
        (BackendKind::Metal, PlatformKind::MacOS | PlatformKind::IOS) => Ok(InteropPlan::new(
            backend,
            platform,
            InteropPath::MetalIoSurface,
            false,
        )),
        (BackendKind::Vulkan, PlatformKind::Linux | PlatformKind::Android) => Ok(InteropPlan::new(
            backend,
            platform,
            InteropPath::VulkanExternalMemoryFd,
            false,
        )),
        (BackendKind::Unknown, _) => Err(TextureTimeError::InteropPlanUnavailable {
            backend,
            platform,
            reason: "unknown or unsupported backend",
        }),
        _ => Err(TextureTimeError::InteropPlanUnavailable {
            backend,
            platform,
            reason: "no planned interop path for backend/platform pair",
        }),
    }
}

/// Texture formats accepted by the Phase 1 API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureTimeFormat {
    /// 8-bit normalized RGBA.
    Rgba8Unorm,
    /// 8-bit normalized BGRA.
    Bgra8Unorm,
}

/// Intended usage for a shared texture target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureTimeUsage {
    /// The texture is sampled by wgpu.
    SampledByWgpu,
    /// GL renders or blits into the target before wgpu samples it.
    RenderedByGlThenSampledByWgpu,
}

/// Descriptor for a texturetime-owned shared target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedTextureDescriptor {
    /// Width in pixels. Must be greater than zero.
    pub width: u32,
    /// Height in pixels. Must be greater than zero.
    pub height: u32,
    /// Pixel format.
    pub format: TextureTimeFormat,
    /// Intended usage.
    pub usage: TextureTimeUsage,
    /// Optional debug label.
    pub label: Option<String>,
}

impl SharedTextureDescriptor {
    /// Creates a descriptor for a texturetime-owned shared target.
    pub fn new(
        width: u32,
        height: u32,
        format: TextureTimeFormat,
        usage: TextureTimeUsage,
    ) -> Self {
        Self {
            width,
            height,
            format,
            usage,
            label: None,
        }
    }

    /// Validates descriptor fields that are backend-independent.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        if self.width == 0 {
            return Err(TextureTimeError::InvalidDescriptor {
                reason: "width must be greater than zero",
            });
        }

        if self.height == 0 {
            return Err(TextureTimeError::InvalidDescriptor {
                reason: "height must be greater than zero",
            });
        }

        Ok(())
    }
}

/// Capability report shape for texturetime.
///
/// Phase 1 does not perform backend-specific runtime detection. Values produced
/// by this crate always set `supports_cpu_fallback` to `false`.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureTimeCapabilities {
    /// Backend represented by this report.
    pub backend: BackendKind,
    /// Planned or detected interop path, when one is available.
    pub interop_path: Option<InteropPath>,
    /// Whether the reported path can avoid CPU readback.
    pub supports_zero_copy: bool,
    /// Always false. CPU fallback is intentionally outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl TextureTimeCapabilities {
    /// Creates a capability report while preserving the no-CPU-fallback contract.
    pub const fn new(
        backend: BackendKind,
        interop_path: Option<InteropPath>,
        supports_zero_copy: bool,
    ) -> Self {
        Self {
            backend,
            interop_path,
            supports_zero_copy,
            supports_cpu_fallback: false,
        }
    }

    /// Creates an unsupported capability report for a backend.
    pub const fn unsupported(backend: BackendKind) -> Self {
        Self::new(backend, None, false)
    }
}

/// Returns Phase 2 capability shape for a backend without runtime detection.
///
/// `supports_cpu_fallback` is always false. GPU-side blits may still happen
/// when producers populate shared targets; CPU readback does not.
pub const fn capabilities_for_backend(backend: BackendKind) -> TextureTimeCapabilities {
    TextureTimeCapabilities::new(backend, planned_interop_path(backend), false)
}

/// Backend-neutral trait implemented by versioned wgpu adapter crates.
///
/// Associated types keep the concrete `wgpu` type universe out of core.
pub trait WgpuAdapter {
    /// Concrete device type owned by a versioned adapter crate.
    type Device;
    /// Concrete texture type owned by a versioned adapter crate.
    type Texture;

    /// Returns the backend represented by this adapter.
    fn backend_kind(&self) -> BackendKind;

    /// Returns capability reporting for this adapter.
    fn capabilities(&self) -> TextureTimeCapabilities;
}

/// Error type for texturetime operations.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureTimeError {
    /// The selected backend is not supported.
    UnsupportedBackend { backend: BackendKind },
    /// The current platform cannot support the requested operation.
    UnsupportedPlatform { reason: &'static str },
    /// The requested texture format is not supported.
    UnsupportedFormat { format: TextureTimeFormat },
    /// The requested usage is not supported.
    UnsupportedUsage { usage: TextureTimeUsage },
    /// A required capability is missing.
    MissingCapability { capability: &'static str },
    /// The descriptor is invalid before backend construction begins.
    InvalidDescriptor { reason: &'static str },
    /// The API shape exists, but the feature is not implemented yet.
    NotImplemented { feature: &'static str },
    /// The backend detected at runtime does not match the expected backend.
    BackendMismatch {
        expected: BackendKind,
        actual: BackendKind,
    },
    /// The versioned adapter could not access the matching wgpu-hal device.
    HalAccessUnavailable { backend: BackendKind },
    /// No planned interop path exists for a backend/platform pair.
    InteropPlanUnavailable {
        backend: BackendKind,
        platform: PlatformKind,
        reason: &'static str,
    },
    /// A documented unsafe interop invariant was violated.
    UnsafeInvariantViolation { invariant: &'static str },
}

impl fmt::Display for TextureTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedBackend { backend } => {
                write!(f, "unsupported backend: {backend:?}")
            }
            Self::UnsupportedPlatform { reason } => {
                write!(f, "unsupported platform: {reason}")
            }
            Self::UnsupportedFormat { format } => {
                write!(f, "unsupported texture format: {format:?}")
            }
            Self::UnsupportedUsage { usage } => {
                write!(f, "unsupported texture usage: {usage:?}")
            }
            Self::MissingCapability { capability } => {
                write!(f, "missing capability: {capability}")
            }
            Self::InvalidDescriptor { reason } => {
                write!(f, "invalid shared texture descriptor: {reason}")
            }
            Self::NotImplemented { feature } => {
                write!(f, "feature is not implemented: {feature}")
            }
            Self::BackendMismatch { expected, actual } => {
                write!(
                    f,
                    "backend mismatch: expected {expected:?}, actual {actual:?}"
                )
            }
            Self::HalAccessUnavailable { backend } => {
                write!(f, "HAL access is unavailable for backend: {backend:?}")
            }
            Self::InteropPlanUnavailable {
                backend,
                platform,
                reason,
            } => {
                write!(
                    f,
                    "interop plan unavailable for backend {backend:?} on platform {platform:?}: {reason}"
                )
            }
            Self::UnsafeInvariantViolation { invariant } => {
                write!(f, "unsafe invariant violation: {invariant}")
            }
        }
    }
}

impl std::error::Error for TextureTimeError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(width: u32, height: u32) -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            width,
            height,
            TextureTimeFormat::Rgba8Unorm,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    #[test]
    fn width_zero_is_invalid() {
        let error = descriptor(0, 1).validate().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason == "width must be greater than zero"
        ));
    }

    #[test]
    fn height_zero_is_invalid() {
        let error = descriptor(1, 0).validate().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason == "height must be greater than zero"
        ));
    }

    #[test]
    fn valid_descriptor_passes_validation() {
        descriptor(1, 1).validate().unwrap();
    }

    #[test]
    fn capabilities_do_not_enable_cpu_fallback() {
        let capabilities = TextureTimeCapabilities::new(
            BackendKind::Vulkan,
            Some(InteropPath::VulkanExternalMemoryFd),
            true,
        );

        assert!(!capabilities.supports_cpu_fallback);
    }

    #[test]
    fn support_helpers_classify_backends() {
        assert!(supports_backend(BackendKind::Vulkan));
        assert!(supports_backend(BackendKind::Metal));
        assert!(supports_backend(BackendKind::Dx12));
        assert!(!supports_backend(BackendKind::Unknown));
    }

    #[test]
    fn generated_capabilities_do_not_enable_cpu_fallback() {
        let capabilities = capabilities_for_backend(BackendKind::Dx12);

        assert!(!capabilities.supports_cpu_fallback);
    }

    #[test]
    fn documentation_states_core_dependency_boundary() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
        let architecture = std::fs::read_to_string(root.join("docs/architecture.md")).unwrap();

        assert!(readme.contains("The core crate does not depend on wgpu or wgpu-hal."));
        assert!(architecture
            .contains("The core crate remains independent from wgpu, wgpu-hal, and GL crates."));
    }

    #[test]
    fn windows_dx12_plan_uses_shared_handle() {
        let plan = plan_interop(BackendKind::Dx12, PlatformKind::Windows).unwrap();

        assert_eq!(plan.path, InteropPath::Dx12D3D11SharedHandle);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn macos_metal_plan_uses_iosurface() {
        let plan = plan_interop(BackendKind::Metal, PlatformKind::MacOS).unwrap();

        assert_eq!(plan.path, InteropPath::MetalIoSurface);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn ios_metal_plan_uses_iosurface() {
        let plan = plan_interop(BackendKind::Metal, PlatformKind::IOS).unwrap();

        assert_eq!(plan.path, InteropPath::MetalIoSurface);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn linux_vulkan_plan_uses_external_memory_fd() {
        let plan = plan_interop(BackendKind::Vulkan, PlatformKind::Linux).unwrap();

        assert_eq!(plan.path, InteropPath::VulkanExternalMemoryFd);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn android_vulkan_plan_uses_external_memory_fd() {
        let plan = plan_interop(BackendKind::Vulkan, PlatformKind::Android).unwrap();

        assert_eq!(plan.path, InteropPath::VulkanExternalMemoryFd);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn unsupported_backend_has_no_plan() {
        let error = plan_interop(BackendKind::Unknown, PlatformKind::Linux).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Unknown,
                platform: PlatformKind::Linux,
                ..
            }
        ));
    }

    #[test]
    fn unsupported_backend_platform_pair_has_no_plan() {
        let error = plan_interop(BackendKind::Metal, PlatformKind::Linux).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Metal,
                platform: PlatformKind::Linux,
                ..
            }
        ));
    }

    #[test]
    fn all_successful_plans_disable_cpu_fallback() {
        let planned_pairs = [
            (BackendKind::Dx12, PlatformKind::Windows),
            (BackendKind::Metal, PlatformKind::MacOS),
            (BackendKind::Metal, PlatformKind::IOS),
            (BackendKind::Vulkan, PlatformKind::Linux),
            (BackendKind::Vulkan, PlatformKind::Android),
        ];

        for (backend, platform) in planned_pairs {
            let plan = plan_interop(backend, platform).unwrap();

            assert!(!plan.supports_cpu_fallback);
        }
    }

    #[test]
    fn current_platform_kind_returns_a_known_variant() {
        assert!(matches!(
            current_platform_kind(),
            PlatformKind::Windows
                | PlatformKind::MacOS
                | PlatformKind::IOS
                | PlatformKind::Linux
                | PlatformKind::Android
                | PlatformKind::Unknown
        ));
    }

    #[test]
    fn phase_3_error_display_is_specific() {
        let mismatch = TextureTimeError::BackendMismatch {
            expected: BackendKind::Vulkan,
            actual: BackendKind::Metal,
        };
        let unavailable = TextureTimeError::HalAccessUnavailable {
            backend: BackendKind::Dx12,
        };
        let invariant = TextureTimeError::UnsafeInvariantViolation {
            invariant: "device identity",
        };

        assert!(mismatch.to_string().contains("backend mismatch"));
        assert!(unavailable
            .to_string()
            .contains("HAL access is unavailable"));
        assert!(invariant.to_string().contains("device identity"));
    }
}
