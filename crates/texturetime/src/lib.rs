#![forbid(unsafe_code)]
//! Public facade for texturetime.
//!
//! texturetime builds shared GPU targets for GL producers and wgpu consumers.
//! Phase 1 exposes the API shape without constructing backend resources.
//!
//! GPU blits may still happen when producers populate shared targets; CPU
//! readback does not.

pub use texturetime_core::{
    BackendKind, InteropPath, SharedTextureDescriptor, TextureTimeCapabilities, TextureTimeError,
    TextureTimeFormat, TextureTimeUsage,
};

/// Builder for a texturetime-owned shared target.
#[derive(Debug, Clone)]
pub struct SharedTextureBuilder {
    desc: SharedTextureDescriptor,
}

impl SharedTextureBuilder {
    /// Creates a builder from a shared texture descriptor.
    pub fn new(desc: SharedTextureDescriptor) -> Self {
        Self { desc }
    }

    /// Returns the descriptor that will be validated during build.
    pub fn descriptor(&self) -> &SharedTextureDescriptor {
        &self.desc
    }

    /// Validates the descriptor and attempts backend construction.
    ///
    /// Phase 1 intentionally returns `NotImplemented` after validation because
    /// native backend interop has not been introduced yet.
    pub fn build(self) -> Result<SharedTexture, TextureTimeError> {
        self.desc.validate()?;

        Err(TextureTimeError::NotImplemented {
            feature: "backend interop construction",
        })
    }
}

/// Opaque shared texture handle.
///
/// Phase 1 does not expose a wgpu texture because no backend resource is
/// constructed yet.
#[derive(Debug)]
pub struct SharedTexture {
    _private: (),
}

/// Returns Phase 1 capability shape for a backend without runtime detection.
///
/// `supports_cpu_fallback` is always false. `supports_zero_copy` is false until
/// backend interop is implemented and verified.
pub const fn capabilities_for_backend(backend: BackendKind) -> TextureTimeCapabilities {
    match backend {
        BackendKind::Vulkan => TextureTimeCapabilities::new(
            BackendKind::Vulkan,
            Some(InteropPath::VulkanExternalMemoryFd),
            false,
        ),
        BackendKind::Metal => TextureTimeCapabilities::new(
            BackendKind::Metal,
            Some(InteropPath::MetalIoSurface),
            false,
        ),
        BackendKind::Dx12 => TextureTimeCapabilities::new(
            BackendKind::Dx12,
            Some(InteropPath::Dx12D3D11SharedHandle),
            false,
        ),
        BackendKind::Unknown => TextureTimeCapabilities::unsupported(BackendKind::Unknown),
        _ => TextureTimeCapabilities::unsupported(backend),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor() -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            64,
            64,
            TextureTimeFormat::Bgra8Unorm,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    #[test]
    fn build_returns_not_implemented_after_validation() {
        let error = SharedTextureBuilder::new(descriptor()).build().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::NotImplemented {
                feature: "backend interop construction"
            }
        ));
    }

    #[test]
    fn build_returns_invalid_descriptor_before_not_implemented() {
        let mut desc = descriptor();
        desc.width = 0;

        let error = SharedTextureBuilder::new(desc).build().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason == "width must be greater than zero"
        ));
    }

    #[test]
    fn facade_capabilities_do_not_enable_cpu_fallback() {
        let capabilities = capabilities_for_backend(BackendKind::Metal);

        assert!(!capabilities.supports_cpu_fallback);
    }
}
