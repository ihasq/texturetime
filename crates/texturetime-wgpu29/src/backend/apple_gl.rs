//! Private Apple GL write target planning boundary.

#![allow(dead_code)]

use texturetime_core::{
    plan_synchronization, AccessState, AccessTracker, BackendKind, GlWriteTargetReadiness,
    GlWriteTargetReadinessReport, InteropPath, PlatformKind, ResourceInitialization,
    ResourceLifecycle, ResourceOwnership, TextureTimeError, TextureTimeFormat,
};

use super::metal::AppleWgpuTextureInspection;

const IOS_DEFERRED_REASON: &str = "iOS OpenGL ES IOSurface binding path is deferred";
const NON_APPLE_REASON: &str =
    "Apple GL IOSurface write target planning is available only on macOS; iOS is deferred";

/// Planned Apple GL binding path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleGlBindingPath {
    MacOsCglTexImageIoSurface2D,
    IosOpenGlesDeferred,
}

/// Planned Apple GL texture target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleGlTextureTarget {
    TextureRectangle,
    Texture2D,
    Deferred,
}

/// Recipe for a future Apple GL write target.
///
/// This is a planning artifact. It does not own GL texture names, framebuffer
/// names, IOSurface objects, Metal textures, or wgpu resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleGlWriteTargetRecipe {
    pub(crate) platform: PlatformKind,
    pub(crate) binding_path: AppleGlBindingPath,
    pub(crate) texture_target: AppleGlTextureTarget,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: TextureTimeFormat,
    pub(crate) requires_current_context: bool,
    pub(crate) requires_fbo: bool,
    pub(crate) requires_full_surface_write: bool,
    pub(crate) supports_cpu_fallback: bool,
}

/// Future Apple GL write target construction steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleGlWriteTargetStep {
    RequireCurrentGlContext,
    CreateGlTextureName,
    BindIoSurfaceToGlTexture,
    CreateFramebuffer,
    AttachTextureToFramebuffer,
    ValidateFramebufferCompleteness,
    EnableGlWriteAccess,
}

pub(crate) const APPLE_GL_WRITE_TARGET_STEPS: [AppleGlWriteTargetStep; 7] = [
    AppleGlWriteTargetStep::RequireCurrentGlContext,
    AppleGlWriteTargetStep::CreateGlTextureName,
    AppleGlWriteTargetStep::BindIoSurfaceToGlTexture,
    AppleGlWriteTargetStep::CreateFramebuffer,
    AppleGlWriteTargetStep::AttachTextureToFramebuffer,
    AppleGlWriteTargetStep::ValidateFramebufferCompleteness,
    AppleGlWriteTargetStep::EnableGlWriteAccess,
];

fn platform_binding_plan(
    platform: PlatformKind,
) -> Result<(AppleGlBindingPath, AppleGlTextureTarget), TextureTimeError> {
    match platform {
        PlatformKind::MacOS => Ok((
            AppleGlBindingPath::MacOsCglTexImageIoSurface2D,
            AppleGlTextureTarget::TextureRectangle,
        )),
        PlatformKind::IOS => Err(TextureTimeError::GlInteropUnavailable {
            backend: BackendKind::Metal,
            platform,
            reason: IOS_DEFERRED_REASON,
        }),
        _ => Err(TextureTimeError::GlInteropUnavailable {
            backend: BackendKind::Metal,
            platform,
            reason: NON_APPLE_REASON,
        }),
    }
}

fn format_is_supported(format: TextureTimeFormat) -> bool {
    matches!(
        format,
        TextureTimeFormat::Rgba8Unorm | TextureTimeFormat::Bgra8Unorm
    )
}

pub(crate) fn describe_apple_gl_write_target_recipe_from_inspection(
    inspection: AppleWgpuTextureInspection,
    platform: PlatformKind,
) -> Result<AppleGlWriteTargetRecipe, TextureTimeError> {
    if inspection.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::GlWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple GL write target planning requires texturetime-owned resources",
        });
    }

    if inspection.lifecycle != ResourceLifecycle::WrappedForWgpu {
        return Err(TextureTimeError::GlWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple GL write target planning requires WrappedForWgpu lifecycle",
        });
    }

    if inspection.initialization != ResourceInitialization::Initialized {
        return Err(TextureTimeError::UninitializedResource {
            backend: BackendKind::Metal,
            resource: "IOSurface-backed texture",
        });
    }

    if inspection.width == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple GL write target width must be greater than zero",
        });
    }

    if inspection.height == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple GL write target height must be greater than zero",
        });
    }

    if !format_is_supported(inspection.format) {
        return Err(TextureTimeError::UnsupportedFormat {
            format: inspection.format,
        });
    }

    let (binding_path, texture_target) = platform_binding_plan(platform)?;

    Ok(AppleGlWriteTargetRecipe {
        platform,
        binding_path,
        texture_target,
        width: inspection.width,
        height: inspection.height,
        format: inspection.format,
        requires_current_context: true,
        requires_fbo: true,
        requires_full_surface_write: true,
        supports_cpu_fallback: false,
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) fn describe_apple_gl_write_target_recipe(
    allocation: &super::metal::AppleWgpuTextureAllocation,
    platform: PlatformKind,
) -> Result<AppleGlWriteTargetRecipe, TextureTimeError> {
    describe_apple_gl_write_target_recipe_from_inspection(
        allocation.gl_write_target_inspection(),
        platform,
    )
}

pub(crate) fn evaluate_apple_gl_write_target_readiness_from_parts(
    inspection: AppleWgpuTextureInspection,
    platform: PlatformKind,
    gl_context_current: bool,
    tracker: Option<&AccessTracker>,
) -> GlWriteTargetReadinessReport {
    let access_state = tracker.map_or(AccessState::Idle, AccessTracker::state);
    let descriptor_matches =
        inspection.width > 0 && inspection.height > 0 && format_is_supported(inspection.format);
    let binding_path_planned =
        describe_apple_gl_write_target_recipe_from_inspection(inspection, platform).is_ok();
    let synchronization = plan_synchronization(InteropPath::MetalIoSurface);
    let synchronization_planned = !synchronization.supports_cpu_fallback;

    let ready = inspection.lifecycle == ResourceLifecycle::WrappedForWgpu
        && inspection.ownership == ResourceOwnership::TextureTimeOwned
        && inspection.initialization == ResourceInitialization::Initialized
        && access_state == AccessState::Idle
        && descriptor_matches
        && gl_context_current
        && binding_path_planned
        && synchronization_planned;
    let readiness = if ready {
        GlWriteTargetReadiness::Ready
    } else {
        GlWriteTargetReadiness::NotReady
    };

    GlWriteTargetReadinessReport::new(
        readiness,
        BackendKind::Metal,
        platform,
        inspection.lifecycle,
        inspection.ownership,
        inspection.initialization,
        access_state,
        descriptor_matches,
        gl_context_current,
        binding_path_planned,
        synchronization_planned,
    )
}

#[cfg(feature = "apple-gl-gleam")]
#[allow(dead_code)]
pub(crate) fn evaluate_apple_gl_write_target_readiness_from_gleam_evidence(
    inspection: AppleWgpuTextureInspection,
    _gl: &texturetime_gleam::GleamGlContext<'_>,
    platform: PlatformKind,
    tracker: Option<&AccessTracker>,
) -> GlWriteTargetReadinessReport {
    evaluate_apple_gl_write_target_readiness_from_parts(inspection, platform, true, tracker)
}

#[cfg(all(
    feature = "apple-gl-gleam",
    any(target_os = "macos", target_os = "ios")
))]
#[allow(dead_code)]
pub(crate) fn evaluate_apple_gl_write_target_readiness_with_gleam(
    allocation: &super::metal::AppleWgpuTextureAllocation,
    gl: &texturetime_gleam::GleamGlContext<'_>,
    platform: PlatformKind,
    tracker: Option<&AccessTracker>,
) -> GlWriteTargetReadinessReport {
    evaluate_apple_gl_write_target_readiness_from_gleam_evidence(
        allocation.gl_write_target_inspection(),
        gl,
        platform,
        tracker,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn inspection() -> AppleWgpuTextureInspection {
        AppleWgpuTextureInspection::new(
            64,
            32,
            TextureTimeFormat::Bgra8Unorm,
            ResourceLifecycle::WrappedForWgpu,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
        )
    }

    #[test]
    fn macos_recipe_uses_cgl_iosurface_binding_path() {
        let recipe = describe_apple_gl_write_target_recipe_from_inspection(
            inspection(),
            PlatformKind::MacOS,
        )
        .unwrap();

        assert_eq!(
            recipe.binding_path,
            AppleGlBindingPath::MacOsCglTexImageIoSurface2D
        );
    }

    #[test]
    fn macos_recipe_uses_texture_rectangle() {
        let recipe = describe_apple_gl_write_target_recipe_from_inspection(
            inspection(),
            PlatformKind::MacOS,
        )
        .unwrap();

        assert_eq!(
            recipe.texture_target,
            AppleGlTextureTarget::TextureRectangle
        );
    }

    #[test]
    fn ios_recipe_is_deferred() {
        let error =
            describe_apple_gl_write_target_recipe_from_inspection(inspection(), PlatformKind::IOS)
                .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::GlInteropUnavailable {
                backend: BackendKind::Metal,
                platform: PlatformKind::IOS,
                reason
            } if reason.contains("deferred")
        ));
    }

    #[test]
    fn recipe_requires_current_context_fbo_full_write_and_no_cpu_fallback() {
        let recipe = describe_apple_gl_write_target_recipe_from_inspection(
            inspection(),
            PlatformKind::MacOS,
        )
        .unwrap();

        assert!(recipe.requires_current_context);
        assert!(recipe.requires_fbo);
        assert!(recipe.requires_full_surface_write);
        assert!(!recipe.supports_cpu_fallback);
    }

    #[test]
    fn non_apple_platform_is_unavailable() {
        let error = describe_apple_gl_write_target_recipe_from_inspection(
            inspection(),
            PlatformKind::Linux,
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::GlInteropUnavailable {
                backend: BackendKind::Metal,
                platform: PlatformKind::Linux,
                ..
            }
        ));
    }

    #[test]
    fn readiness_is_not_ready_without_context_evidence() {
        let report = evaluate_apple_gl_write_target_readiness_from_parts(
            inspection(),
            PlatformKind::MacOS,
            false,
            None,
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::NotReady);
        assert!(!report.gl_context_current);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn readiness_can_become_ready_for_gl_target_creation_with_context_evidence() {
        let report = evaluate_apple_gl_write_target_readiness_from_parts(
            inspection(),
            PlatformKind::MacOS,
            true,
            None,
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::Ready);
        assert!(report.gl_context_current);
        assert!(report.binding_path_planned);
        assert!(report.synchronization_planned);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn readiness_is_not_ready_if_lifecycle_is_not_wrapped_for_wgpu() {
        let mut input = inspection();
        input.lifecycle = ResourceLifecycle::WrappedForMetal;

        let report = evaluate_apple_gl_write_target_readiness_from_parts(
            input,
            PlatformKind::MacOS,
            true,
            None,
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::NotReady);
        assert_eq!(report.lifecycle, ResourceLifecycle::WrappedForMetal);
    }

    #[test]
    fn readiness_is_not_ready_if_initialization_is_not_initialized() {
        let mut input = inspection();
        input.initialization = ResourceInitialization::Uninitialized;

        let report = evaluate_apple_gl_write_target_readiness_from_parts(
            input,
            PlatformKind::MacOS,
            true,
            None,
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::NotReady);
        assert_eq!(report.initialization, ResourceInitialization::Uninitialized);
    }

    #[test]
    fn readiness_is_not_ready_if_access_tracker_is_not_idle() {
        let tracker = AccessTracker::new();
        let permit = tracker.begin_gl_write().unwrap();

        let report = evaluate_apple_gl_write_target_readiness_from_parts(
            inspection(),
            PlatformKind::MacOS,
            true,
            Some(&tracker),
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::NotReady);
        assert_eq!(report.access_state, AccessState::GlWriting);

        drop(permit);
    }

    #[test]
    fn recipe_steps_are_planning_only() {
        assert_eq!(
            APPLE_GL_WRITE_TARGET_STEPS,
            [
                AppleGlWriteTargetStep::RequireCurrentGlContext,
                AppleGlWriteTargetStep::CreateGlTextureName,
                AppleGlWriteTargetStep::BindIoSurfaceToGlTexture,
                AppleGlWriteTargetStep::CreateFramebuffer,
                AppleGlWriteTargetStep::AttachTextureToFramebuffer,
                AppleGlWriteTargetStep::ValidateFramebufferCompleteness,
                AppleGlWriteTargetStep::EnableGlWriteAccess,
            ]
        );
        assert_eq!(
            AppleGlBindingPath::IosOpenGlesDeferred,
            AppleGlBindingPath::IosOpenGlesDeferred
        );
        assert_eq!(
            AppleGlTextureTarget::Deferred,
            AppleGlTextureTarget::Deferred
        );
    }

    #[test]
    fn apple_gl_gleam_feature_is_optional() {
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let manifest = std::fs::read_to_string(manifest_path).unwrap();

        assert!(manifest.contains("apple-gl-gleam = [\"dep:texturetime-gleam\"]"));
        assert!(manifest.contains("texturetime-gleam"));
        assert!(manifest.contains("optional = true"));
        assert!(manifest.contains("default = []"));
    }

    #[test]
    fn source_guardrail_rejects_actual_gl_object_calls() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let sources = [
            "src/backend/apple_gl.rs",
            "src/backend/metal.rs",
            "../texturetime-gleam/src/lib.rs",
        ];
        let forbidden = [
            ["CGLTexImage", "IOSurface2D"].concat(),
            ["glGen", "Textures"].concat(),
            ["glBind", "Texture"].concat(),
            ["glTex", "Image2D"].concat(),
            ["glFramebuffer", "Texture"].concat(),
            ["glBlit", "Framebuffer"].concat(),
            ["glRead", "Pixels"].concat(),
            ["gl", "Flush"].concat(),
        ];

        for relative in sources {
            let source = std::fs::read_to_string(manifest_dir.join(relative)).unwrap();
            for forbidden in &forbidden {
                assert!(
                    !source.contains(forbidden),
                    "{relative} contains forbidden GL operation {forbidden}"
                );
            }
        }
    }

    #[test]
    fn public_api_exposes_no_gl_or_native_handles() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let public_sources = [
            std::fs::read_to_string(manifest_dir.join("src/lib.rs")).unwrap(),
            std::fs::read_to_string(manifest_dir.join("../texturetime/src/lib.rs")).unwrap(),
            std::fs::read_to_string(manifest_dir.join("../texturetime-gleam/src/lib.rs")).unwrap(),
        ];

        for source in public_sources {
            for forbidden in [
                "GLuint",
                "GlTextureId",
                "GlFramebufferId",
                "pub struct GlWriteTarget",
                "gl_texture_id",
                "framebuffer_id",
                "IOSurfaceRef",
                "IOSurfaceID",
                "MTLTexture",
                "MTLDevice",
                "CGLContextObj",
                "CFTypeRef",
                "raw_iosurface",
                "raw_mtl_texture",
                "pub fn wgpu_texture",
            ] {
                assert!(!source.contains(forbidden));
            }
        }
    }
}
