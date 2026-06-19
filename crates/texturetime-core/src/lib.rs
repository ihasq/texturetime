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
}
