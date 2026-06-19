//! Private Metal / IOSurface construction boundary.

use core::fmt;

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
    //! Apple framework imports for IOSurface allocation stay behind this target
    //! gate.

    use objc2::{rc::Retained, runtime::AnyObject, AnyThread};
    use objc2_foundation::{NSDictionary, NSNumber};
    use objc2_io_surface::{
        IOSurface, IOSurfacePropertyKey, IOSurfacePropertyKeyBytesPerElement,
        IOSurfacePropertyKeyBytesPerRow, IOSurfacePropertyKeyHeight,
        IOSurfacePropertyKeyPixelFormat, IOSurfacePropertyKeyWidth,
    };
    use texturetime_core::{BackendKind, TextureTimeError};

    use super::{plan_iosurface_properties, AppleMetalIoSurfaceDescriptor};

    pub(super) type RetainedIoSurface = Retained<IOSurface>;
    type IoSurfaceProperties = NSDictionary<IOSurfacePropertyKey, AnyObject>;

    pub(super) fn build_iosurface_properties(
        desc: &AppleMetalIoSurfaceDescriptor,
    ) -> Result<Retained<IoSurfaceProperties>, TextureTimeError> {
        let plan = plan_iosurface_properties(desc)?;

        // SAFETY: These are immutable property-key symbols exported by the
        // IOSurface framework. The references are used only while constructing
        // an NSDictionary that retains/copies its inputs.
        let keys = unsafe {
            [
                IOSurfacePropertyKeyWidth,
                IOSurfacePropertyKeyHeight,
                IOSurfacePropertyKeyBytesPerElement,
                IOSurfacePropertyKeyBytesPerRow,
                IOSurfacePropertyKeyPixelFormat,
            ]
        };
        let objects: [Retained<AnyObject>; 5] = [
            NSNumber::new_u32(plan.width).into(),
            NSNumber::new_u32(plan.height).into(),
            NSNumber::new_usize(plan.bytes_per_element).into(),
            NSNumber::new_usize(plan.bytes_per_row).into(),
            NSNumber::new_u32(plan.pixel_format.as_ostype()).into(),
        ];

        Ok(NSDictionary::from_retained_objects(&keys, &objects))
    }

    pub(super) fn allocate_iosurface(
        properties: &IoSurfaceProperties,
    ) -> Result<RetainedIoSurface, TextureTimeError> {
        IOSurface::initWithProperties(IOSurface::alloc(), properties).ok_or(
            TextureTimeError::NativeAllocationFailed {
                backend: BackendKind::Metal,
                resource: "IOSurface",
                reason: "IOSurface allocation returned nil",
            },
        )
    }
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

/// Planned IOSurface pixel format code.
///
/// This is a planning artifact. It is converted to an Apple OSType/FourCC only
/// inside Apple-target allocation code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleIoSurfacePixelFormatCode {
    Rgba8,
    Bgra8,
}

impl AppleIoSurfacePixelFormatCode {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const fn as_ostype(self) -> u32 {
        // IOSurface stores pixel formats as OSType/FourCC values. Spell the
        // codes as ASCII bytes instead of unchecked decimal constants.
        match self {
            Self::Rgba8 => u32::from_be_bytes([b'R', b'G', b'B', b'A']),
            Self::Bgra8 => u32::from_be_bytes([b'B', b'G', b'R', b'A']),
        }
    }
}

/// Pure plan for IOSurface creation properties.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppleIoSurfacePropertiesPlan {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes_per_element: usize,
    pub(crate) bytes_per_row: usize,
    pub(crate) pixel_format: AppleIoSurfacePixelFormatCode,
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

/// Backend-private owner for a texturetime-owned IOSurface allocation.
///
/// This is not a public resource handle. It does not expose IOSurface raw
/// handles, Metal textures, GL targets, or wgpu resources.
#[allow(dead_code)]
pub(crate) struct AppleIoSurfaceAllocation {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    _surface: apple::RetainedIoSurface,
    descriptor: AppleMetalIoSurfaceDescriptor,
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
}

impl fmt::Debug for AppleIoSurfaceAllocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleIoSurfaceAllocation")
            .field("descriptor", &self.descriptor)
            .field("lifecycle", &self.lifecycle)
            .field("ownership", &self.ownership)
            .finish_non_exhaustive()
    }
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

pub(crate) fn map_iosurface_pixel_format_code(
    pixel_format: AppleMetalPixelFormat,
) -> AppleIoSurfacePixelFormatCode {
    match pixel_format {
        AppleMetalPixelFormat::Rgba8Unorm => AppleIoSurfacePixelFormatCode::Rgba8,
        AppleMetalPixelFormat::Bgra8Unorm => AppleIoSurfacePixelFormatCode::Bgra8,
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

fn validate_apple_iosurface_descriptor(
    desc: &AppleMetalIoSurfaceDescriptor,
) -> Result<(), TextureTimeError> {
    if desc.width == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "IOSurface width must be greater than zero",
        });
    }

    if desc.height == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "IOSurface height must be greater than zero",
        });
    }

    if desc.plane != 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 8 IOSurface allocation requires plane 0",
        });
    }

    if desc.storage_mode != AppleMetalStorageMode::Shared {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 8 IOSurface allocation requires shared storage",
        });
    }

    if desc.usage != AppleMetalTextureUsage::ShaderRead {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 8 IOSurface allocation only plans shader-read Metal usage",
        });
    }

    Ok(())
}

pub(crate) fn plan_iosurface_properties(
    desc: &AppleMetalIoSurfaceDescriptor,
) -> Result<AppleIoSurfacePropertiesPlan, TextureTimeError> {
    validate_apple_iosurface_descriptor(desc)?;

    let width = usize::try_from(desc.width).map_err(|_| TextureTimeError::InvalidDescriptor {
        reason: "IOSurface width does not fit usize",
    })?;
    let bytes_per_row = width
        .checked_mul(4)
        .ok_or(TextureTimeError::InvalidDescriptor {
            reason: "IOSurface bytes_per_row overflow",
        })?;

    Ok(AppleIoSurfacePropertiesPlan {
        width: desc.width,
        height: desc.height,
        bytes_per_element: 4,
        bytes_per_row,
        pixel_format: map_iosurface_pixel_format_code(desc.pixel_format),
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

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) fn allocate_iosurface_for_plan(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleIoSurfaceAllocation, TextureTimeError> {
    let recipe = describe_apple_metal_recipe(plan)?;
    let descriptor = plan_apple_iosurface_descriptor(plan)?;
    if recipe.descriptor != descriptor {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface recipe descriptor changed during allocation planning",
        });
    }

    validate_apple_iosurface_descriptor(&descriptor)?;
    let properties = apple::build_iosurface_properties(&descriptor)?;
    let surface = apple::allocate_iosurface(&properties)?;

    Ok(AppleIoSurfaceAllocation {
        _surface: surface,
        descriptor,
        lifecycle: ResourceLifecycle::AllocatedNative,
        ownership: ResourceOwnership::TextureTimeOwned,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[allow(dead_code)]
pub(crate) fn allocate_iosurface_for_plan(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleIoSurfaceAllocation, TextureTimeError> {
    let recipe = describe_apple_metal_recipe(plan)?;
    let descriptor = plan_apple_iosurface_descriptor(plan)?;
    if recipe.descriptor != descriptor {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface recipe descriptor changed during allocation planning",
        });
    }

    validate_apple_iosurface_descriptor(&descriptor)?;
    let _properties = plan_iosurface_properties(&descriptor)?;

    Err(TextureTimeError::UnsupportedPlatform {
        reason: "IOSurface allocation requires target_os = \"macos\" or target_os = \"ios\"",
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
    fn maps_apple_pixel_format_to_iosurface_code() {
        assert_eq!(
            map_iosurface_pixel_format_code(AppleMetalPixelFormat::Rgba8Unorm),
            AppleIoSurfacePixelFormatCode::Rgba8
        );
        assert_eq!(
            map_iosurface_pixel_format_code(AppleMetalPixelFormat::Bgra8Unorm),
            AppleIoSurfacePixelFormatCode::Bgra8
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
    fn descriptor_to_iosurface_properties_plan_is_explicit() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let properties = plan_iosurface_properties(&descriptor).unwrap();

        assert_eq!(properties.width, 64);
        assert_eq!(properties.height, 32);
        assert_eq!(properties.bytes_per_element, 4);
        assert_eq!(properties.bytes_per_row, 64 * 4);
        assert_eq!(
            properties.pixel_format,
            AppleIoSurfacePixelFormatCode::Rgba8
        );
    }

    #[test]
    fn iosurface_properties_bytes_per_row_covers_width() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::IOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let properties = plan_iosurface_properties(&descriptor).unwrap();

        assert_eq!(properties.bytes_per_element, 4);
        assert!(properties.bytes_per_row >= descriptor.width as usize * 4);
        assert_eq!(
            properties.pixel_format,
            AppleIoSurfacePixelFormatCode::Bgra8
        );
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
    fn allocation_recipe_still_starts_with_iosurface_allocation() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let recipe = describe_apple_metal_recipe(&plan).unwrap();

        assert_eq!(
            recipe.steps.first(),
            Some(&AppleMetalConstructionStep::AllocateIoSurface)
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
    fn non_metal_plan_is_rejected_before_allocation() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = describe_apple_metal_recipe(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::BackendMismatch {
                expected: BackendKind::Metal,
                actual: BackendKind::Vulkan
            }
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn non_apple_iosurface_allocation_stub_returns_unsupported_platform() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = allocate_iosurface_for_plan(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::UnsupportedPlatform { .. }
        ));
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[test]
    #[ignore = "requires Apple IOSurface runtime"]
    fn allocates_iosurface_for_valid_metal_plan() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );

        let allocation = allocate_iosurface_for_plan(&plan).unwrap();

        assert_eq!(allocation.lifecycle, ResourceLifecycle::AllocatedNative);
        assert_eq!(allocation.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(allocation.descriptor.width, 64);
        assert_eq!(allocation.descriptor.height, 32);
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

    #[test]
    fn public_api_does_not_expose_apple_raw_handles() {
        let crate_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
        let facade_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../texturetime/src/lib.rs");
        let public_sources = [
            std::fs::read_to_string(crate_root).unwrap(),
            std::fs::read_to_string(facade_root).unwrap(),
        ];

        for source in public_sources {
            for forbidden in [
                "IOSurfaceRef",
                "IOSurfaceID",
                "CFTypeRef",
                "CFDictionaryRef",
                "MTLTexture",
                "MTLDevice",
                "mach_port_t",
                "raw_iosurface",
            ] {
                assert!(!source.contains(forbidden));
            }
        }
    }
}
