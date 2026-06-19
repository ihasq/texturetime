#![forbid(unsafe_code)]
//! Public facade for texturetime.
//!
//! texturetime builds shared GPU targets for GL producers and wgpu consumers.
//! The facade exposes the API shape without constructing backend resources yet.
//!
//! GPU blits may still happen when producers populate shared targets; CPU
//! readback does not.

pub use texturetime_core::*;

#[cfg(feature = "wgpu29")]
pub use texturetime_wgpu29 as wgpu29;

#[cfg(feature = "gleam")]
pub use texturetime_gleam as gleam;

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
    /// This intentionally returns `NotImplemented` after validation because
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
/// The current facade does not expose a wgpu texture because no backend resource is
/// constructed yet.
#[derive(Debug)]
pub struct SharedTexture {
    _private: (),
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
