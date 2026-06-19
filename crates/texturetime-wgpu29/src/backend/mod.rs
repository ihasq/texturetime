//! Private backend construction boundaries.

pub(crate) mod apple_gl;
mod dx12;
mod metal;
mod vulkan;

use texturetime_core::{
    plan_synchronization, AccessState, BackendKind, InteropPath, PlatformKind, ResourceLifecycle,
    ResourceOwnership, SynchronizationPlan, TextureTimeError,
};

/// Private plan handed to backend implementations before native construction.
///
/// This is not public API and contains no raw native handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NativeConstructionPlan {
    pub(crate) backend: BackendKind,
    pub(crate) interop_path: InteropPath,
    pub(crate) ownership: ResourceOwnership,
    pub(crate) initial_lifecycle: ResourceLifecycle,
    pub(crate) synchronization: SynchronizationPlan,
    pub(crate) requires_gl_wrap: bool,
    pub(crate) requires_wgpu_wrap: bool,
}

pub(crate) trait BackendDriver {
    fn backend_kind(&self) -> BackendKind;

    fn interop_path(&self) -> InteropPath;

    fn validate_build_plan(&self, plan: &crate::Wgpu29BuildPlan) -> Result<(), TextureTimeError>;

    fn describe_native_construction(
        &self,
        plan: &crate::Wgpu29BuildPlan,
    ) -> Result<NativeConstructionPlan, TextureTimeError>;
}

pub(crate) fn describe_native_construction_for_plan(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<NativeConstructionPlan, TextureTimeError> {
    match (plan.interop.backend, plan.interop.path) {
        (BackendKind::Metal, InteropPath::MetalIoSurface) => {
            metal::driver().describe_native_construction(plan)
        }
        (BackendKind::Vulkan, InteropPath::VulkanExternalMemoryFd) => {
            vulkan::driver().describe_native_construction(plan)
        }
        (BackendKind::Dx12, InteropPath::Dx12D3D11SharedHandle) => {
            dx12::driver().describe_native_construction(plan)
        }
        _ => Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: "backend/path pair is not planned for native construction",
        }),
    }
}

pub(crate) fn validate_common_build_plan<D>(
    driver: &D,
    plan: &crate::Wgpu29BuildPlan,
    platform_is_planned: fn(PlatformKind) -> bool,
    unsupported_platform_reason: &'static str,
) -> Result<(), TextureTimeError>
where
    D: BackendDriver,
{
    let backend = driver.backend_kind();

    if plan.interop.backend != backend {
        return Err(TextureTimeError::BackendMismatch {
            expected: backend,
            actual: plan.interop.backend,
        });
    }

    if plan.hal.backend != backend {
        return Err(TextureTimeError::BackendMismatch {
            expected: backend,
            actual: plan.hal.backend,
        });
    }

    if !plan.hal.available {
        return Err(TextureTimeError::HalAccessUnavailable { backend });
    }

    if plan.interop.path != driver.interop_path() {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend,
            platform: plan.interop.platform,
            reason: "backend/path pair is not planned for native construction",
        });
    }

    if !platform_is_planned(plan.interop.platform) {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend,
            platform: plan.interop.platform,
            reason: unsupported_platform_reason,
        });
    }

    if plan.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "native construction requires texturetime-owned resources",
        });
    }

    if plan.lifecycle != ResourceLifecycle::Planned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "native construction description starts from Planned lifecycle",
        });
    }

    if plan.access_state != AccessState::Idle {
        return Err(TextureTimeError::AccessConflict {
            current: plan.access_state,
            requested: AccessState::Idle,
        });
    }

    let expected_sync = plan_synchronization(driver.interop_path());
    if plan.synchronization != expected_sync {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "synchronization plan must match interop path",
        });
    }

    if plan.synchronization.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "native construction must not enable CPU fallback",
        });
    }

    Ok(())
}

pub(crate) fn native_plan_from_validated<D>(
    driver: &D,
    plan: &crate::Wgpu29BuildPlan,
) -> NativeConstructionPlan
where
    D: BackendDriver,
{
    NativeConstructionPlan {
        backend: driver.backend_kind(),
        interop_path: driver.interop_path(),
        ownership: plan.ownership,
        initial_lifecycle: plan.lifecycle,
        synchronization: plan.synchronization,
        requires_gl_wrap: true,
        requires_wgpu_wrap: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HalAccessReport, Wgpu29BuildPlan, Wgpu29TextureDescriptorPlan};
    use texturetime_core::{
        InteropPlan, SharedTextureDescriptor, SynchronizationPath, TextureTimeFormat,
        TextureTimeUsage,
    };

    fn descriptor() -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            16,
            16,
            TextureTimeFormat::Rgba8Unorm,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    fn texture_plan() -> Wgpu29TextureDescriptorPlan {
        Wgpu29TextureDescriptorPlan {
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
        }
    }

    fn build_plan(
        backend: BackendKind,
        platform: PlatformKind,
        path: InteropPath,
    ) -> Wgpu29BuildPlan {
        Wgpu29BuildPlan {
            descriptor: descriptor(),
            interop: InteropPlan::new(backend, platform, path, false),
            texture: texture_plan(),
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
    fn selector_rejects_backend_path_mismatch() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
        );

        let error = describe_native_construction_for_plan(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Vulkan,
                ..
            }
        ));
    }

    #[test]
    fn selector_rejects_unknown_backend() {
        let plan = build_plan(
            BackendKind::Unknown,
            PlatformKind::Linux,
            InteropPath::VulkanExternalMemoryFd,
        );

        let error = describe_native_construction_for_plan(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Unknown,
                ..
            }
        ));
    }

    #[test]
    fn platform_mismatch_error_names_target_cfg_boundary() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
        );

        let error = describe_native_construction_for_plan(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Metal,
                platform: PlatformKind::Linux,
                ..
            }
        ));
        assert!(error.to_string().contains("target_os"));
    }

    #[test]
    fn native_plan_preserves_phase_6_contract() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::VulkanExternalMemoryFd,
        );
        let native = describe_native_construction_for_plan(&plan).unwrap();

        assert_eq!(native.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(native.initial_lifecycle, ResourceLifecycle::Planned);
        assert!(native.requires_gl_wrap);
        assert!(native.requires_wgpu_wrap);
        assert_eq!(
            native.synchronization.path,
            SynchronizationPath::VulkanExternalSemaphoreFd
        );
        assert!(!native.synchronization.supports_cpu_fallback);
    }
}
