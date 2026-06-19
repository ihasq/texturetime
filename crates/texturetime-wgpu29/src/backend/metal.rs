//! Private Metal / IOSurface construction boundary.

use texturetime_core::{
    plan_synchronization, BackendKind, InteropPath, PlatformKind, ResourceLifecycle,
    ResourceOwnership, TextureTimeError, TextureTimeFormat,
};

use super::{BackendDriver, NativeConstructionPlan};

const UNSUPPORTED_PLATFORM_REASON: &str =
    "Metal IOSurface construction is planned only for target_os = \"macos\" or target_os = \"ios\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedMetalIoSurface;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple {
    //! Apple framework imports for future construction steps stay behind this
    //! target gate.
}

/// Planned Apple Metal pixel format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalPixelFormat {
    Rgba8Unorm,
    Bgra8Unorm,
}

/// Planned Apple Metal texture storage mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalStorageMode {
    Shared,
    #[expect(dead_code, reason = "reserved for future Apple descriptor planning")]
    Private,
}

/// Planned Apple Metal texture usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalTextureUsage {
    ShaderRead,
    #[expect(dead_code, reason = "reserved for future Apple descriptor planning")]
    RenderTarget,
}

/// Pure descriptor for a future IOSurface-backed Metal texture.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleMetalIoSurfaceDescriptor {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: AppleMetalPixelFormat,
    pub(crate) storage_mode: AppleMetalStorageMode,
    pub(crate) usage: AppleMetalTextureUsage,
    pub(crate) plane: usize,
}

/// Future Apple construction steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalConstructionStep {
    AllocateIoSurface,
    CreateMetalTextureFromIoSurface,
    CreateHalMetalTexture,
    WrapWithWgpuTexture,
    CreateGlWriteTarget,
    EstablishSynchronization,
}

/// Recipe for a future Apple Metal / IOSurface construction path.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleMetalConstructionRecipe {
    pub(crate) descriptor: AppleMetalIoSurfaceDescriptor,
    pub(crate) steps: Vec<AppleMetalConstructionStep>,
    pub(crate) owns_resources: bool,
    pub(crate) supports_cpu_fallback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MetalDriver {
    _planned: PlannedMetalIoSurface,
}

pub(crate) const fn driver() -> MetalDriver {
    MetalDriver {
        _planned: PlannedMetalIoSurface,
    }
}

fn platform_is_planned(platform: PlatformKind) -> bool {
    matches!(platform, PlatformKind::MacOS | PlatformKind::IOS)
}

pub(crate) fn map_apple_pixel_format(format: TextureTimeFormat) -> AppleMetalPixelFormat {
    match format {
        TextureTimeFormat::Rgba8Unorm => AppleMetalPixelFormat::Rgba8Unorm,
        TextureTimeFormat::Bgra8Unorm => AppleMetalPixelFormat::Bgra8Unorm,
    }
}

pub(crate) fn plan_apple_iosurface_descriptor(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleMetalIoSurfaceDescriptor, TextureTimeError> {
    if plan.interop.backend != BackendKind::Metal {
        return Err(TextureTimeError::BackendMismatch {
            expected: BackendKind::Metal,
            actual: plan.interop.backend,
        });
    }

    if plan.interop.path != InteropPath::MetalIoSurface {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: "Apple IOSurface descriptor planning requires MetalIoSurface",
        });
    }

    if !platform_is_planned(plan.interop.platform) {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: UNSUPPORTED_PLATFORM_REASON,
        });
    }

    if plan.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning requires texturetime-owned resources",
        });
    }

    if plan.lifecycle != ResourceLifecycle::Planned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning starts from Planned lifecycle",
        });
    }

    if plan.texture.dimension != wgpu::TextureDimension::D2 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires D2 textures",
        });
    }

    if plan.texture.mip_level_count != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires one mip level",
        });
    }

    if plan.texture.sample_count != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires sample_count = 1",
        });
    }

    if plan.texture.size.depth_or_array_layers != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires one array layer",
        });
    }

    if plan.synchronization != plan_synchronization(InteropPath::MetalIoSurface) {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning requires Metal synchronization plan",
        });
    }

    if plan.synchronization.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning must not enable CPU fallback",
        });
    }

    Ok(AppleMetalIoSurfaceDescriptor {
        width: plan.texture.size.width,
        height: plan.texture.size.height,
        pixel_format: map_apple_pixel_format(plan.descriptor.format),
        storage_mode: AppleMetalStorageMode::Shared,
        usage: AppleMetalTextureUsage::ShaderRead,
        plane: 0,
    })
}

pub(crate) fn describe_apple_metal_recipe(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleMetalConstructionRecipe, TextureTimeError> {
    let descriptor = plan_apple_iosurface_descriptor(plan)?;

    Ok(AppleMetalConstructionRecipe {
        descriptor,
        steps: vec![
            AppleMetalConstructionStep::AllocateIoSurface,
            AppleMetalConstructionStep::CreateMetalTextureFromIoSurface,
            AppleMetalConstructionStep::CreateHalMetalTexture,
            AppleMetalConstructionStep::WrapWithWgpuTexture,
            AppleMetalConstructionStep::CreateGlWriteTarget,
            AppleMetalConstructionStep::EstablishSynchronization,
        ],
        owns_resources: false,
        supports_cpu_fallback: false,
    })
}

impl BackendDriver for MetalDriver {
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Metal
    }

    fn interop_path(&self) -> InteropPath {
        InteropPath::MetalIoSurface
    }

    fn validate_build_plan(&self, plan: &crate::Wgpu29BuildPlan) -> Result<(), TextureTimeError> {
        super::validate_common_build_plan(
            self,
            plan,
            platform_is_planned,
            UNSUPPORTED_PLATFORM_REASON,
        )
    }

    fn describe_native_construction(
        &self,
        plan: &crate::Wgpu29BuildPlan,
    ) -> Result<NativeConstructionPlan, TextureTimeError> {
        self.validate_build_plan(plan)?;
        let _recipe = describe_apple_metal_recipe(plan)?;

        Ok(super::native_plan_from_validated(self, plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HalAccessReport, Wgpu29BuildPlan, Wgpu29TextureDescriptorPlan};
    use std::path::Path;
    use texturetime_core::{
        plan_synchronization, AccessState, InteropPlan, SharedTextureDescriptor, TextureTimeUsage,
    };

    fn descriptor(format: TextureTimeFormat) -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            64,
            32,
            format,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    fn build_plan(
        backend: BackendKind,
        platform: PlatformKind,
        path: InteropPath,
        format: TextureTimeFormat,
    ) -> Wgpu29BuildPlan {
        Wgpu29BuildPlan {
            descriptor: descriptor(format),
            interop: InteropPlan::new(backend, platform, path, false),
            texture: Wgpu29TextureDescriptorPlan {
                size: wgpu::Extent3d {
                    width: 64,
                    height: 32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: crate::map_texture_format(format),
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
            },
            hal: HalAccessReport {
                backend,
                available: true,
            },
            ownership: ResourceOwnership::TextureTimeOwned,
            lifecycle: ResourceLifecycle::Planned,
            synchronization: plan_synchronization(path),
            access_state: AccessState::Idle,
        }
    }

    #[test]
    fn platform_filter_matches_metal_target_cfg_plan() {
        assert!(platform_is_planned(PlatformKind::MacOS));
        assert!(platform_is_planned(PlatformKind::IOS));
        assert!(!platform_is_planned(PlatformKind::Linux));
        assert!(!platform_is_planned(PlatformKind::Windows));
        assert!(!platform_is_planned(PlatformKind::Android));
    }

    #[test]
    fn marker_is_only_a_planned_path_token() {
        assert_eq!(PlannedMetalIoSurface, PlannedMetalIoSurface);
    }

    #[test]
    fn maps_rgba8_unorm_to_apple_pixel_format() {
        assert_eq!(
            map_apple_pixel_format(TextureTimeFormat::Rgba8Unorm),
            AppleMetalPixelFormat::Rgba8Unorm
        );
    }

    #[test]
    fn maps_bgra8_unorm_to_apple_pixel_format() {
        assert_eq!(
            map_apple_pixel_format(TextureTimeFormat::Bgra8Unorm),
            AppleMetalPixelFormat::Bgra8Unorm
        );
    }

    #[test]
    fn metal_build_plan_produces_apple_iosurface_descriptor() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );

        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        assert_eq!(descriptor.width, 64);
        assert_eq!(descriptor.height, 32);
        assert_eq!(descriptor.pixel_format, AppleMetalPixelFormat::Bgra8Unorm);
        assert_eq!(descriptor.storage_mode, AppleMetalStorageMode::Shared);
        assert_eq!(descriptor.usage, AppleMetalTextureUsage::ShaderRead);
        assert_eq!(descriptor.plane, 0);
    }

    #[test]
    fn non_metal_backend_fails_apple_descriptor_planning() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = plan_apple_iosurface_descriptor(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::BackendMismatch {
                expected: BackendKind::Metal,
                actual: BackendKind::Vulkan
            }
        ));
    }

    #[test]
    fn non_metal_iosurface_path_fails_apple_descriptor_planning() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::VulkanExternalMemoryFd,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = plan_apple_iosurface_descriptor(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Metal,
                ..
            }
        ));
    }

    #[test]
    fn recipe_steps_are_in_required_order() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::IOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let recipe = describe_apple_metal_recipe(&plan).unwrap();

        assert_eq!(
            recipe.steps,
            vec![
                AppleMetalConstructionStep::AllocateIoSurface,
                AppleMetalConstructionStep::CreateMetalTextureFromIoSurface,
                AppleMetalConstructionStep::CreateHalMetalTexture,
                AppleMetalConstructionStep::WrapWithWgpuTexture,
                AppleMetalConstructionStep::CreateGlWriteTarget,
                AppleMetalConstructionStep::EstablishSynchronization,
            ]
        );
    }

    #[test]
    fn recipe_is_planning_only_and_preserves_no_cpu_fallback() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let recipe = describe_apple_metal_recipe(&plan).unwrap();

        assert_eq!(
            recipe.descriptor.pixel_format,
            AppleMetalPixelFormat::Rgba8Unorm
        );
        assert!(!recipe.owns_resources);
        assert!(!recipe.supports_cpu_fallback);
    }

    #[test]
    fn apple_dependencies_are_target_specific_in_manifest() {
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let manifest = std::fs::read_to_string(manifest_path).unwrap();
        let normal_dependency_section = manifest
            .split("[target.'cfg(any(target_os = \"macos\", target_os = \"ios\"))'.dependencies]")
            .next()
            .unwrap();

        assert!(manifest.contains(
            "[target.'cfg(any(target_os = \"macos\", target_os = \"ios\"))'.dependencies]"
        ));
        for crate_name in [
            "objc2",
            "objc2-foundation",
            "objc2-core-foundation",
            "objc2-metal",
            "objc2-io-surface",
        ] {
            assert!(manifest.contains(crate_name));
            assert!(!normal_dependency_section.contains(crate_name));
        }

        assert!(!manifest
            .lines()
            .any(|line| line.trim_start().starts_with("io_surface")));
        assert!(!manifest
            .lines()
            .any(|line| line.trim_start().starts_with("io-surface =")));
        assert!(!manifest
            .lines()
            .any(|line| line.trim_start().starts_with("metal =")));
    }
}
