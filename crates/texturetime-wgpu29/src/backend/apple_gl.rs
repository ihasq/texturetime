//! Private Apple GL write target planning boundary.

#![allow(dead_code)]

use core::fmt;
#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
use std::cell::Cell;

use texturetime_core::{
    plan_synchronization, AccessState, AccessTracker, BackendKind, CrossApiSyncOutcome,
    CrossApiSyncState, CrossApiSyncWaitConfig, CrossApiSynchronizationDirection,
    FramePipelineConfig, FramePipelineOutcome, FramePipelineReadiness,
    FramePipelineReadinessReport, FramePipelineStage, GlBlitFilter, GlRect, GlWriteOutcome,
    GlWriteTargetReadiness, GlWriteTargetReadinessReport, InteropPath, PlatformKind,
    ResourceConstructionConfig, ResourceConstructionOutcome, ResourceConstructionReadiness,
    ResourceConstructionReadinessReport, ResourceConstructionStage, ResourceInitialization,
    ResourceLifecycle, ResourceOwnership, SurfaceFrameConfig, SurfaceFrameOutcome,
    SurfaceFrameReadiness, SurfaceFrameReadinessReport, TextureTimeError, TextureTimeFormat,
    WgpuCommandSubmissionOutcome, WgpuCommandSubmissionReadiness,
    WgpuCommandSubmissionReadinessReport, WgpuReadLeaseOutcome, WgpuReadLeaseReadiness,
    WgpuReadLeaseReadinessReport, WgpuReadPermit, WgpuRenderOutputLoadPolicy,
    WgpuRenderOutputStorePolicy, WgpuRenderPassEncodingOutcome, WgpuRenderPassEncodingReadiness,
    WgpuRenderPassEncodingReadinessReport, WgpuRenderPipelineOutcome, WgpuRenderPipelineReadiness,
    WgpuRenderPipelineReadinessReport, WgpuSampledBindingOutcome, WgpuSampledBindingReadiness,
    WgpuSampledBindingReadinessReport, WgpuSamplerFilter, WgpuSamplerPlan, WgpuSubmissionStrategy,
    WgpuSubmissionWaitConfig,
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

#[cfg(feature = "apple-gl-gleam")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppleCglPixelFormatPlan {
    pub(crate) internal_format: u32,
    pub(crate) format: u32,
    pub(crate) ty: u32,
}

#[cfg(feature = "apple-gl-gleam")]
pub(crate) fn plan_cgl_pixel_format(
    format: TextureTimeFormat,
) -> Result<AppleCglPixelFormatPlan, TextureTimeError> {
    Ok(match format {
        TextureTimeFormat::Rgba8Unorm => AppleCglPixelFormatPlan {
            internal_format: gleam::gl::RGBA,
            format: gleam::gl::RGBA,
            ty: gleam::gl::UNSIGNED_BYTE,
        },
        TextureTimeFormat::Bgra8Unorm => AppleCglPixelFormatPlan {
            internal_format: gleam::gl::RGBA,
            format: gleam::gl::BGRA,
            ty: gleam::gl::UNSIGNED_INT_8_8_8_8_REV,
        },
    })
}

#[cfg(feature = "apple-gl-gleam")]
pub(crate) fn validate_framebuffer_status(status: u32) -> Result<(), TextureTimeError> {
    if status == gleam::gl::FRAMEBUFFER_COMPLETE {
        Ok(())
    } else {
        Err(TextureTimeError::GlFramebufferIncomplete {
            backend: BackendKind::Metal,
            status,
        })
    }
}

#[cfg(feature = "apple-gl-gleam")]
pub(crate) fn map_gl_blit_filter(filter: GlBlitFilter) -> u32 {
    match filter {
        GlBlitFilter::Nearest => gleam::gl::NEAREST,
        GlBlitFilter::Linear => gleam::gl::LINEAR,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleGlWriteTargetState {
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
    sync_state: CrossApiSyncState,
}

impl AppleGlWriteTargetState {
    fn ready_for_blit() -> Self {
        Self {
            lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::Clean,
        }
    }

    fn pending_wgpu_sync() -> Self {
        Self {
            sync_state: CrossApiSyncState::GlWritePendingWgpuSync,
            ..Self::ready_for_blit()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleWgpuReadLeaseState {
    target_lifecycle: ResourceLifecycle,
    backing_lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
    access_state: AccessState,
    sync_state: CrossApiSyncState,
    descriptor_matches: bool,
    texture_usage_allows_binding: bool,
}

impl AppleWgpuReadLeaseState {
    fn ready() -> Self {
        Self {
            target_lifecycle: ResourceLifecycle::WrappedForGl,
            backing_lifecycle: ResourceLifecycle::WrappedForWgpu,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            access_state: AccessState::Idle,
            sync_state: CrossApiSyncState::Clean,
            descriptor_matches: true,
            texture_usage_allows_binding: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleWgpuSampledBindingState {
    read_lease: AppleWgpuReadLeaseState,
    read_lease_ready: bool,
    sampler_planned: bool,
    bind_group_layout_planned: bool,
}

impl AppleWgpuSampledBindingState {
    fn ready() -> Self {
        Self {
            read_lease: AppleWgpuReadLeaseState::ready(),
            read_lease_ready: true,
            sampler_planned: true,
            bind_group_layout_planned: true,
        }
    }
}

/// Fixed Phase 18 private sampled bind group layout plan.
///
/// This is a planning artifact. It does not own a bind group layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wgpu29SampledBindGroupLayoutPlan {
    pub(crate) texture_binding: u32,
    pub(crate) sampler_binding: u32,
}

impl Default for Wgpu29SampledBindGroupLayoutPlan {
    fn default() -> Self {
        Self {
            texture_binding: 0,
            sampler_binding: 1,
        }
    }
}

/// Private WGSL used by the Phase 19 sampled render pipeline package.
///
/// The shader contract is fixed to group 0 binding 0 for the sampled texture
/// and group 0 binding 1 for the sampler.
pub(crate) const PRIVATE_SAMPLING_SHADER_WGSL: &str = r#"
struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0)
var texturetime_texture: texture_2d<f32>;

@group(0) @binding(1)
var texturetime_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var uvs = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 2.0),
        vec2<f32>(2.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );

    var out: VertexOut;
    out.position = vec4<f32>(positions[vertex_index], 0.0, 1.0);
    out.uv = uvs[vertex_index];
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    return textureSample(texturetime_texture, texturetime_sampler, in.uv);
}
"#;

/// Fixed Phase 19 private sampled pipeline layout plan.
///
/// This is a planning artifact. It does not own a pipeline layout.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Wgpu29SamplingPipelineLayoutPlan {
    pub(crate) sampled_bind_group_index: u32,
}

/// Fixed Phase 19 private sampled render pipeline plan.
///
/// This is a planning artifact. It does not own a render pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wgpu29SamplingRenderPipelinePlan {
    pub(crate) color_target_format: TextureTimeFormat,
    pub(crate) sampled_bind_group_index: u32,
}

impl Wgpu29SamplingRenderPipelinePlan {
    fn new(color_target_format: TextureTimeFormat) -> Self {
        Self {
            color_target_format,
            sampled_bind_group_index: 0,
        }
    }
}

pub(crate) const PRIVATE_SAMPLED_BIND_GROUP_INDEX: u32 = 0;
pub(crate) const PRIVATE_FULLSCREEN_TRIANGLE_VERTEX_START: u32 = 0;
pub(crate) const PRIVATE_FULLSCREEN_TRIANGLE_VERTEX_END: u32 = 3;
pub(crate) const PRIVATE_FULLSCREEN_TRIANGLE_INSTANCE_START: u32 = 0;
pub(crate) const PRIVATE_FULLSCREEN_TRIANGLE_INSTANCE_END: u32 = 1;

/// Fixed Phase 20 caller-provided output attachment plan.
///
/// This is a planning artifact. It does not own or create an output texture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wgpu29RenderTargetPlan {
    pub(crate) format: TextureTimeFormat,
    pub(crate) load_policy: WgpuRenderOutputLoadPolicy,
    pub(crate) store_policy: WgpuRenderOutputStorePolicy,
}

impl Wgpu29RenderTargetPlan {
    pub(crate) const fn new(format: TextureTimeFormat) -> Self {
        Self {
            format,
            load_policy: WgpuRenderOutputLoadPolicy::Load,
            store_policy: WgpuRenderOutputStorePolicy::Store,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleWgpuSamplingPipelineState {
    sampled_binding_ready: bool,
    color_target_format: TextureTimeFormat,
    shader_planned: bool,
    pipeline_layout_planned: bool,
    render_pipeline_planned: bool,
}

impl AppleWgpuSamplingPipelineState {
    fn ready(color_target_format: TextureTimeFormat) -> Self {
        Self {
            sampled_binding_ready: true,
            color_target_format,
            shader_planned: true,
            pipeline_layout_planned: true,
            render_pipeline_planned: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleWgpuRenderPassEncodingState {
    sampled_binding_ready: bool,
    render_pipeline_ready: bool,
    access_state: AccessState,
    sync_state: CrossApiSyncState,
    output_format: TextureTimeFormat,
    output_load_op_planned: bool,
    output_store_op_planned: bool,
}

impl AppleWgpuRenderPassEncodingState {
    fn ready(output_format: TextureTimeFormat) -> Self {
        Self {
            sampled_binding_ready: true,
            render_pipeline_ready: true,
            access_state: AccessState::WgpuReading,
            sync_state: CrossApiSyncState::Clean,
            output_format,
            output_load_op_planned: true,
            output_store_op_planned: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleWgpuCommandSubmissionState {
    sampled_binding_ready: bool,
    render_pipeline_ready: bool,
    render_pass_encoding_ready: bool,
    output_view_provided: bool,
    queue_provided: bool,
    sync_state: CrossApiSyncState,
    access_state: AccessState,
    strategy: WgpuSubmissionStrategy,
}

impl AppleWgpuCommandSubmissionState {
    fn ready() -> Self {
        Self {
            sampled_binding_ready: true,
            render_pipeline_ready: true,
            render_pass_encoding_ready: true,
            output_view_provided: true,
            queue_provided: true,
            sync_state: CrossApiSyncState::Clean,
            access_state: AccessState::WgpuReading,
            strategy: WgpuSubmissionStrategy::BlockingDevicePoll,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleFramePipelineState {
    target_lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
    access_state: AccessState,
    sync_state: CrossApiSyncState,
    output_view_provided: bool,
    queue_provided: bool,
    gl_context_current: bool,
    can_blit_from_current_read_framebuffer: bool,
    can_synchronize_gl_to_wgpu: bool,
    can_create_sampled_binding_package: bool,
    can_create_sampling_pipeline_package: bool,
    can_submit_wgpu_commands: bool,
}

impl AppleFramePipelineState {
    fn ready() -> Self {
        Self {
            target_lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            access_state: AccessState::Idle,
            sync_state: CrossApiSyncState::Clean,
            output_view_provided: true,
            queue_provided: true,
            gl_context_current: true,
            can_blit_from_current_read_framebuffer: true,
            can_synchronize_gl_to_wgpu: true,
            can_create_sampled_binding_package: true,
            can_create_sampling_pipeline_package: true,
            can_submit_wgpu_commands: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleSurfaceFrameState {
    frame_pipeline_ready: bool,
    surface_provided: bool,
    queue_provided: bool,
    surface_format: TextureTimeFormat,
    output_view_created: bool,
    present_planned: bool,
}

impl AppleSurfaceFrameState {
    fn ready() -> Self {
        Self {
            frame_pipeline_ready: true,
            surface_provided: true,
            queue_provided: true,
            surface_format: TextureTimeFormat::Bgra8Unorm,
            output_view_created: true,
            present_planned: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleResourceConstructionState {
    backend: BackendKind,
    platform: PlatformKind,
    descriptor_valid: bool,
    interop_plan_available: bool,
    hal_access_available: bool,
    gl_context_current: bool,
    construction_description_available: bool,
    apple_iosurface_plan_available: bool,
    apple_metal_texture_plan_available: bool,
    apple_wgpu_wrap_preflight_available: bool,
    apple_gl_target_plan_available: bool,
}

impl AppleResourceConstructionState {
    fn ready() -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            descriptor_valid: true,
            interop_plan_available: true,
            hal_access_available: true,
            gl_context_current: true,
            construction_description_available: true,
            apple_iosurface_plan_available: true,
            apple_metal_texture_plan_available: true,
            apple_wgpu_wrap_preflight_available: true,
            apple_gl_target_plan_available: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AppleSurfaceFrameAcquisitionFailure {
    Timeout,
    Occluded,
    Outdated,
    Lost,
    Validation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleGlClientWaitResult {
    AlreadySignaled,
    ConditionSatisfied,
    TimeoutExpired,
    WaitFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AppleWgpuSubmissionCompletion {
    Completed,
    TimedOut,
    Failed,
}

fn validate_gl_blit_preconditions(
    state: AppleGlWriteTargetState,
    source_rect: GlRect,
) -> Result<(), TextureTimeError> {
    if state.lifecycle != ResourceLifecycle::WrappedForGl {
        return Err(TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "GL blit requires WrappedForGl lifecycle",
        });
    }

    if state.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "GL blit requires texturetime-owned resources",
        });
    }

    if state.initialization != ResourceInitialization::Initialized {
        return Err(TextureTimeError::UninitializedResource {
            backend: BackendKind::Metal,
            resource: "macOS CGL IOSurface target",
        });
    }

    if state.sync_state != CrossApiSyncState::Clean {
        return Err(TextureTimeError::SynchronizationRequired {
            backend: BackendKind::Metal,
            reason: "GL write target has pending cross-API synchronization",
        });
    }

    source_rect.validate_non_empty_for_backend(BackendKind::Metal)
}

fn apply_successful_gl_blit_state(state: &mut AppleGlWriteTargetState) -> GlWriteOutcome {
    state.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;
    GlWriteOutcome::full_surface_pending_wgpu_sync()
}

fn validate_gl_to_wgpu_sync_preconditions(
    state: AppleGlWriteTargetState,
    tracker: &AccessTracker,
    config: CrossApiSyncWaitConfig,
) -> Result<(), TextureTimeError> {
    config.validate()?;

    if state.lifecycle != ResourceLifecycle::WrappedForGl {
        return Err(TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "GL-to-wgpu synchronization requires WrappedForGl lifecycle",
        });
    }

    if state.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "GL-to-wgpu synchronization requires texturetime-owned resources",
        });
    }

    if state.initialization != ResourceInitialization::Initialized {
        return Err(TextureTimeError::UninitializedResource {
            backend: BackendKind::Metal,
            resource: "macOS CGL IOSurface target",
        });
    }

    if state.sync_state != CrossApiSyncState::GlWritePendingWgpuSync {
        return Err(TextureTimeError::InvalidCrossApiSyncState {
            backend: BackendKind::Metal,
            current: state.sync_state,
            expected: CrossApiSyncState::GlWritePendingWgpuSync,
        });
    }

    let current = tracker.state();
    if current != AccessState::Idle {
        return Err(TextureTimeError::AccessConflict {
            current,
            requested: AccessState::Idle,
        });
    }

    Ok(())
}

fn evaluate_apple_wgpu_read_lease_readiness_from_state(
    state: AppleWgpuReadLeaseState,
) -> WgpuReadLeaseReadinessReport {
    let ready = state.target_lifecycle == ResourceLifecycle::WrappedForGl
        && state.backing_lifecycle == ResourceLifecycle::WrappedForWgpu
        && state.ownership == ResourceOwnership::TextureTimeOwned
        && state.initialization == ResourceInitialization::Initialized
        && state.access_state == AccessState::Idle
        && state.sync_state == CrossApiSyncState::Clean
        && state.descriptor_matches
        && state.texture_usage_allows_binding;
    let readiness = if ready {
        WgpuReadLeaseReadiness::Ready
    } else {
        WgpuReadLeaseReadiness::NotReady
    };

    WgpuReadLeaseReadinessReport::new(
        readiness,
        BackendKind::Metal,
        state.target_lifecycle,
        state.ownership,
        state.initialization,
        state.access_state,
        state.sync_state,
        state.descriptor_matches,
        state.texture_usage_allows_binding,
    )
}

fn validate_apple_wgpu_read_lease_preconditions(
    state: AppleWgpuReadLeaseState,
) -> Result<(), TextureTimeError> {
    if state.target_lifecycle != ResourceLifecycle::WrappedForGl
        || state.backing_lifecycle != ResourceLifecycle::WrappedForWgpu
        || state.initialization != ResourceInitialization::Initialized
    {
        return Err(TextureTimeError::InvalidWgpuReadLeaseState {
            backend: BackendKind::Metal,
            lifecycle: state.target_lifecycle,
            initialization: state.initialization,
            sync_state: state.sync_state,
        });
    }

    if state.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::WgpuReadLeaseUnavailable {
            backend: BackendKind::Metal,
            reason: "private wgpu read lease requires texturetime-owned resources",
        });
    }

    if state.sync_state != CrossApiSyncState::Clean {
        return Err(TextureTimeError::WgpuReadLeaseUnavailable {
            backend: BackendKind::Metal,
            reason: "resource has pending GL write synchronization",
        });
    }

    if state.access_state != AccessState::Idle {
        return Err(TextureTimeError::AccessConflict {
            current: state.access_state,
            requested: AccessState::WgpuReading,
        });
    }

    if !state.descriptor_matches {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "private wgpu read lease requires matching view descriptor",
        });
    }

    if !state.texture_usage_allows_binding {
        return Err(TextureTimeError::WgpuReadLeaseUnavailable {
            backend: BackendKind::Metal,
            reason: "private wgpu read lease requires TEXTURE_BINDING usage",
        });
    }

    Ok(())
}

fn begin_wgpu_read_lease_access(
    tracker: &AccessTracker,
) -> Result<WgpuReadPermit<'_>, TextureTimeError> {
    tracker.begin_wgpu_read()
}

const fn successful_wgpu_read_lease_outcome() -> WgpuReadLeaseOutcome {
    WgpuReadLeaseOutcome::private_clean_wgpu_read()
}

fn evaluate_apple_wgpu_sampled_binding_readiness_from_state(
    state: AppleWgpuSampledBindingState,
) -> WgpuSampledBindingReadinessReport {
    let ready = state.read_lease_ready
        && state.sampler_planned
        && state.bind_group_layout_planned
        && evaluate_apple_wgpu_read_lease_readiness_from_state(state.read_lease).readiness
            == WgpuReadLeaseReadiness::Ready;
    let readiness = if ready {
        WgpuSampledBindingReadiness::Ready
    } else {
        WgpuSampledBindingReadiness::NotReady
    };

    WgpuSampledBindingReadinessReport::new(
        readiness,
        BackendKind::Metal,
        state.read_lease.target_lifecycle,
        state.read_lease.ownership,
        state.read_lease.initialization,
        state.read_lease.access_state,
        state.read_lease.sync_state,
        state.read_lease_ready,
        state.read_lease.texture_usage_allows_binding,
        state.sampler_planned,
        state.bind_group_layout_planned,
    )
}

fn validate_apple_wgpu_sampled_binding_preconditions(
    state: AppleWgpuSampledBindingState,
) -> Result<(), TextureTimeError> {
    validate_apple_wgpu_read_lease_preconditions(state.read_lease)?;

    if !state.read_lease_ready {
        return Err(TextureTimeError::WgpuSampledBindingUnavailable {
            backend: BackendKind::Metal,
            reason: "private sampled binding requires a ready wgpu read lease",
        });
    }

    if !state.sampler_planned {
        return Err(TextureTimeError::WgpuSampledBindingUnavailable {
            backend: BackendKind::Metal,
            reason: "private sampled binding requires a sampler plan",
        });
    }

    if !state.bind_group_layout_planned {
        return Err(TextureTimeError::WgpuSampledBindingUnavailable {
            backend: BackendKind::Metal,
            reason: "private sampled binding requires a bind group layout plan",
        });
    }

    Ok(())
}

fn validate_apple_wgpu_sampled_binding_readiness_report(
    report: &WgpuSampledBindingReadinessReport,
) -> Result<(), TextureTimeError> {
    if report.readiness != WgpuSampledBindingReadiness::Ready {
        if report.sync_state != CrossApiSyncState::Clean
            || report.lifecycle != ResourceLifecycle::WrappedForGl
            || report.initialization != ResourceInitialization::Initialized
        {
            return Err(TextureTimeError::InvalidWgpuSampledBindingState {
                backend: report.backend,
                lifecycle: report.lifecycle,
                initialization: report.initialization,
                sync_state: report.sync_state,
            });
        }

        if report.access_state != AccessState::Idle {
            return Err(TextureTimeError::AccessConflict {
                current: report.access_state,
                requested: AccessState::WgpuReading,
            });
        }

        return Err(TextureTimeError::WgpuSampledBindingUnavailable {
            backend: report.backend,
            reason: "private sampled binding requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private sampled binding must not enable CPU fallback",
        });
    }

    Ok(())
}

const fn successful_sampled_binding_outcome(
    sampler_plan: WgpuSamplerPlan,
) -> WgpuSampledBindingOutcome {
    WgpuSampledBindingOutcome {
        access_state_during_binding: AccessState::WgpuReading,
        sync_state: CrossApiSyncState::Clean,
        sampler_filter: sampler_plan.mag_filter,
        supports_cpu_fallback: false,
    }
}

fn color_target_format_is_supported(format: TextureTimeFormat) -> bool {
    matches!(
        format,
        TextureTimeFormat::Bgra8Unorm | TextureTimeFormat::Rgba8Unorm
    )
}

fn validate_sampling_render_target_format(
    format: TextureTimeFormat,
) -> Result<(), TextureTimeError> {
    if color_target_format_is_supported(format) {
        Ok(())
    } else {
        Err(TextureTimeError::UnsupportedRenderTargetFormat { format })
    }
}

fn evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(
    state: AppleWgpuSamplingPipelineState,
) -> WgpuRenderPipelineReadinessReport {
    let ready = state.sampled_binding_ready
        && state.shader_planned
        && state.pipeline_layout_planned
        && state.render_pipeline_planned
        && color_target_format_is_supported(state.color_target_format);
    let readiness = if ready {
        WgpuRenderPipelineReadiness::Ready
    } else {
        WgpuRenderPipelineReadiness::NotReady
    };

    WgpuRenderPipelineReadinessReport::new(
        readiness,
        BackendKind::Metal,
        state.sampled_binding_ready,
        state.color_target_format,
        state.shader_planned,
        state.pipeline_layout_planned,
        state.render_pipeline_planned,
    )
}

fn validate_apple_wgpu_sampling_pipeline_readiness_report(
    report: &WgpuRenderPipelineReadinessReport,
) -> Result<(), TextureTimeError> {
    validate_sampling_render_target_format(report.color_target_format)?;

    if report.readiness != WgpuRenderPipelineReadiness::Ready {
        return Err(TextureTimeError::WgpuRenderPipelineUnavailable {
            backend: report.backend,
            reason: "private sampled render pipeline requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private sampled render pipeline must not enable CPU fallback",
        });
    }

    Ok(())
}

fn validate_sampling_pipeline_layout_plan(
    plan: &Wgpu29SamplingPipelineLayoutPlan,
) -> Result<(), TextureTimeError> {
    if plan.sampled_bind_group_index == 0 {
        Ok(())
    } else {
        Err(TextureTimeError::WgpuPipelineCreationFailed {
            backend: BackendKind::Metal,
            resource: "PipelineLayout",
            reason: "Phase 19 sampled pipeline layout requires bind group index 0",
        })
    }
}

fn validate_sampling_render_pipeline_plan(
    plan: &Wgpu29SamplingRenderPipelinePlan,
) -> Result<(), TextureTimeError> {
    validate_sampling_render_target_format(plan.color_target_format)?;

    if plan.sampled_bind_group_index == 0 {
        Ok(())
    } else {
        Err(TextureTimeError::WgpuPipelineCreationFailed {
            backend: BackendKind::Metal,
            resource: "RenderPipeline",
            reason: "Phase 19 sampled render pipeline requires bind group index 0",
        })
    }
}

const fn successful_sampling_pipeline_outcome(
    plan: &Wgpu29SamplingRenderPipelinePlan,
) -> WgpuRenderPipelineOutcome {
    WgpuRenderPipelineOutcome::private_sampled_pipeline(
        plan.color_target_format,
        plan.sampled_bind_group_index,
    )
}

fn render_output_policy_is_supported(plan: &Wgpu29RenderTargetPlan) -> bool {
    matches!(plan.load_policy, WgpuRenderOutputLoadPolicy::Load)
        && matches!(plan.store_policy, WgpuRenderOutputStorePolicy::Store)
}

fn validate_render_target_plan(plan: &Wgpu29RenderTargetPlan) -> Result<(), TextureTimeError> {
    validate_sampling_render_target_format(plan.format)?;

    if !matches!(plan.load_policy, WgpuRenderOutputLoadPolicy::Load) {
        return Err(TextureTimeError::UnsupportedRenderOutputPolicy {
            reason: "Phase 20 supports Load output policy only",
        });
    }

    if !matches!(plan.store_policy, WgpuRenderOutputStorePolicy::Store) {
        return Err(TextureTimeError::UnsupportedRenderOutputPolicy {
            reason: "Phase 20 supports Store output policy only",
        });
    }

    Ok(())
}

fn map_render_output_load_policy(
    policy: WgpuRenderOutputLoadPolicy,
) -> Result<wgpu::LoadOp<wgpu::Color>, TextureTimeError> {
    match policy {
        WgpuRenderOutputLoadPolicy::Load => Ok(wgpu::LoadOp::Load),
        WgpuRenderOutputLoadPolicy::ClearTransparent => {
            Err(TextureTimeError::UnsupportedRenderOutputPolicy {
                reason: "ClearTransparent output policy is reserved for a later phase",
            })
        }
        _ => Err(TextureTimeError::UnsupportedRenderOutputPolicy {
            reason: "unknown render output load policy",
        }),
    }
}

fn map_render_output_store_policy(
    policy: WgpuRenderOutputStorePolicy,
) -> Result<wgpu::StoreOp, TextureTimeError> {
    match policy {
        WgpuRenderOutputStorePolicy::Store => Ok(wgpu::StoreOp::Store),
        _ => Err(TextureTimeError::UnsupportedRenderOutputPolicy {
            reason: "unknown render output store policy",
        }),
    }
}

fn evaluate_apple_wgpu_render_pass_encoding_readiness_from_state(
    state: AppleWgpuRenderPassEncodingState,
) -> WgpuRenderPassEncodingReadinessReport {
    let ready = state.sampled_binding_ready
        && state.render_pipeline_ready
        && state.access_state == AccessState::WgpuReading
        && state.sync_state == CrossApiSyncState::Clean
        && color_target_format_is_supported(state.output_format)
        && state.output_load_op_planned
        && state.output_store_op_planned;
    let readiness = if ready {
        WgpuRenderPassEncodingReadiness::Ready
    } else {
        WgpuRenderPassEncodingReadiness::NotReady
    };

    WgpuRenderPassEncodingReadinessReport::new(
        readiness,
        BackendKind::Metal,
        state.sampled_binding_ready,
        state.render_pipeline_ready,
        state.access_state,
        state.sync_state,
        state.output_format,
        state.output_load_op_planned,
        state.output_store_op_planned,
    )
}

fn validate_apple_wgpu_render_pass_encoding_readiness_report(
    report: &WgpuRenderPassEncodingReadinessReport,
) -> Result<(), TextureTimeError> {
    validate_sampling_render_target_format(report.output_format)?;

    if report.readiness != WgpuRenderPassEncodingReadiness::Ready {
        if report.access_state != AccessState::WgpuReading
            || report.sync_state != CrossApiSyncState::Clean
        {
            return Err(TextureTimeError::InvalidWgpuRenderPassEncodingState {
                backend: report.backend,
                access_state: report.access_state,
                sync_state: report.sync_state,
            });
        }

        return Err(TextureTimeError::WgpuRenderPassEncodingUnavailable {
            backend: report.backend,
            reason: "private render pass encoding requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private render pass encoding must not enable CPU fallback",
        });
    }

    Ok(())
}

fn render_pass_encoding_state_from_packages(
    binding_outcome: WgpuSampledBindingOutcome,
    pipeline_outcome: WgpuRenderPipelineOutcome,
    target_plan: &Wgpu29RenderTargetPlan,
) -> AppleWgpuRenderPassEncodingState {
    AppleWgpuRenderPassEncodingState {
        sampled_binding_ready: binding_outcome.access_state_during_binding
            == AccessState::WgpuReading
            && binding_outcome.sync_state == CrossApiSyncState::Clean
            && !binding_outcome.supports_cpu_fallback,
        render_pipeline_ready: pipeline_outcome.sampled_binding_group_index
            == PRIVATE_SAMPLED_BIND_GROUP_INDEX
            && pipeline_outcome.color_target_format == target_plan.format
            && !pipeline_outcome.supports_cpu_fallback,
        access_state: binding_outcome.access_state_during_binding,
        sync_state: binding_outcome.sync_state,
        output_format: target_plan.format,
        output_load_op_planned: matches!(target_plan.load_policy, WgpuRenderOutputLoadPolicy::Load),
        output_store_op_planned: matches!(
            target_plan.store_policy,
            WgpuRenderOutputStorePolicy::Store
        ),
    }
}

fn validate_render_pass_package_contract(
    binding_outcome: WgpuSampledBindingOutcome,
    pipeline_outcome: WgpuRenderPipelineOutcome,
    target_plan: &Wgpu29RenderTargetPlan,
) -> Result<(), TextureTimeError> {
    validate_render_target_plan(target_plan)?;

    if binding_outcome.sync_state != CrossApiSyncState::Clean
        || binding_outcome.access_state_during_binding != AccessState::WgpuReading
    {
        return Err(TextureTimeError::InvalidWgpuRenderPassEncodingState {
            backend: BackendKind::Metal,
            access_state: binding_outcome.access_state_during_binding,
            sync_state: binding_outcome.sync_state,
        });
    }

    if binding_outcome.supports_cpu_fallback || pipeline_outcome.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private render pass encoding must not enable CPU fallback",
        });
    }

    if pipeline_outcome.color_target_format != target_plan.format {
        return Err(TextureTimeError::WgpuRenderPassEncodingUnavailable {
            backend: BackendKind::Metal,
            reason: "render pipeline color target format must match output target format",
        });
    }

    if pipeline_outcome.sampled_binding_group_index != PRIVATE_SAMPLED_BIND_GROUP_INDEX {
        return Err(TextureTimeError::WgpuRenderPassEncodingUnavailable {
            backend: BackendKind::Metal,
            reason: "private render pass encoding requires bind group index 0",
        });
    }

    let state =
        render_pass_encoding_state_from_packages(binding_outcome, pipeline_outcome, target_plan);
    let report = evaluate_apple_wgpu_render_pass_encoding_readiness_from_state(state);
    validate_apple_wgpu_render_pass_encoding_readiness_report(&report)
}

const fn successful_render_pass_encoding_outcome() -> WgpuRenderPassEncodingOutcome {
    WgpuRenderPassEncodingOutcome::private_fullscreen_triangle_sampled_encoding(
        PRIVATE_SAMPLED_BIND_GROUP_INDEX,
    )
}

fn validate_wgpu_submission_wait_config(
    config: WgpuSubmissionWaitConfig,
) -> Result<(), TextureTimeError> {
    config.validate()
}

fn evaluate_apple_wgpu_command_submission_readiness_from_state(
    state: AppleWgpuCommandSubmissionState,
) -> WgpuCommandSubmissionReadinessReport {
    let ready = state.sampled_binding_ready
        && state.render_pipeline_ready
        && state.render_pass_encoding_ready
        && state.output_view_provided
        && state.queue_provided
        && state.sync_state == CrossApiSyncState::Clean
        && state.access_state == AccessState::WgpuReading
        && state.strategy == WgpuSubmissionStrategy::BlockingDevicePoll;
    let readiness = if ready {
        WgpuCommandSubmissionReadiness::Ready
    } else {
        WgpuCommandSubmissionReadiness::NotReady
    };

    WgpuCommandSubmissionReadinessReport::new(
        readiness,
        BackendKind::Metal,
        state.sampled_binding_ready,
        state.render_pipeline_ready,
        state.render_pass_encoding_ready,
        state.output_view_provided,
        state.queue_provided,
        state.sync_state,
        state.access_state,
        state.strategy,
    )
}

fn validate_apple_wgpu_command_submission_readiness_report(
    report: &WgpuCommandSubmissionReadinessReport,
) -> Result<(), TextureTimeError> {
    if report.readiness != WgpuCommandSubmissionReadiness::Ready {
        return Err(TextureTimeError::WgpuCommandSubmissionUnavailable {
            backend: report.backend,
            reason: "private command submission requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private command submission must not enable CPU fallback",
        });
    }

    Ok(())
}

fn command_submission_state_from_packages(
    target_sync_state: CrossApiSyncState,
    binding_outcome: WgpuSampledBindingOutcome,
    pipeline_outcome: WgpuRenderPipelineOutcome,
    render_pass_outcome: WgpuRenderPassEncodingOutcome,
) -> AppleWgpuCommandSubmissionState {
    AppleWgpuCommandSubmissionState {
        sampled_binding_ready: binding_outcome.access_state_during_binding
            == AccessState::WgpuReading
            && binding_outcome.sync_state == CrossApiSyncState::Clean
            && !binding_outcome.supports_cpu_fallback,
        render_pipeline_ready: pipeline_outcome.sampled_binding_group_index
            == PRIVATE_SAMPLED_BIND_GROUP_INDEX
            && !pipeline_outcome.supports_cpu_fallback,
        render_pass_encoding_ready: render_pass_outcome.drew_fullscreen_triangle
            && render_pass_outcome.sampled_binding_group_index == PRIVATE_SAMPLED_BIND_GROUP_INDEX
            && render_pass_outcome.sync_state == CrossApiSyncState::Clean
            && render_pass_outcome.access_state_during_encoding == AccessState::WgpuReading
            && !render_pass_outcome.supports_cpu_fallback,
        output_view_provided: true,
        queue_provided: true,
        sync_state: target_sync_state,
        access_state: binding_outcome.access_state_during_binding,
        strategy: WgpuSubmissionStrategy::BlockingDevicePoll,
    }
}

fn validate_wgpu_command_submission_contract(
    target_sync_state: CrossApiSyncState,
    binding_outcome: WgpuSampledBindingOutcome,
    pipeline_outcome: WgpuRenderPipelineOutcome,
    render_pass_outcome: WgpuRenderPassEncodingOutcome,
) -> Result<(), TextureTimeError> {
    if target_sync_state != CrossApiSyncState::Clean
        || binding_outcome.sync_state != CrossApiSyncState::Clean
        || render_pass_outcome.sync_state != CrossApiSyncState::Clean
    {
        return Err(TextureTimeError::WgpuCommandSubmissionUnavailable {
            backend: BackendKind::Metal,
            reason: "private command submission requires Clean synchronization state",
        });
    }

    if binding_outcome.access_state_during_binding != AccessState::WgpuReading
        || render_pass_outcome.access_state_during_encoding != AccessState::WgpuReading
    {
        return Err(TextureTimeError::WgpuCommandSubmissionUnavailable {
            backend: BackendKind::Metal,
            reason: "private command submission requires WgpuReading access",
        });
    }

    if binding_outcome.supports_cpu_fallback
        || pipeline_outcome.supports_cpu_fallback
        || render_pass_outcome.supports_cpu_fallback
    {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private command submission must not enable CPU fallback",
        });
    }

    let state = command_submission_state_from_packages(
        target_sync_state,
        binding_outcome,
        pipeline_outcome,
        render_pass_outcome,
    );
    let report = evaluate_apple_wgpu_command_submission_readiness_from_state(state);
    validate_apple_wgpu_command_submission_readiness_report(&report)
}

fn mark_wgpu_read_submission_pending(state: &mut AppleGlWriteTargetState) {
    state.sync_state = CrossApiSyncState::WgpuReadPendingGlSync;
}

fn apply_wgpu_submission_completion_state(
    state: &mut AppleGlWriteTargetState,
    previous_sync_state: CrossApiSyncState,
    completion: AppleWgpuSubmissionCompletion,
    config: WgpuSubmissionWaitConfig,
) -> Result<WgpuCommandSubmissionOutcome, TextureTimeError> {
    match completion {
        AppleWgpuSubmissionCompletion::Completed => {
            state.sync_state = CrossApiSyncState::Clean;
            Ok(WgpuCommandSubmissionOutcome::blocking_device_poll_success(
                previous_sync_state,
            ))
        }
        AppleWgpuSubmissionCompletion::TimedOut => {
            Err(TextureTimeError::WgpuCommandSubmissionTimedOut {
                backend: BackendKind::Metal,
                timeout_ns: config.timeout_ns,
            })
        }
        AppleWgpuSubmissionCompletion::Failed => {
            Err(TextureTimeError::WgpuCommandCompletionFailed {
                backend: BackendKind::Metal,
                reason: "device poll did not prove completion",
            })
        }
    }
}

fn evaluate_apple_frame_pipeline_readiness_from_state(
    state: AppleFramePipelineState,
) -> FramePipelineReadinessReport {
    let ready = state.target_lifecycle == ResourceLifecycle::WrappedForGl
        && state.ownership == ResourceOwnership::TextureTimeOwned
        && state.initialization == ResourceInitialization::Initialized
        && state.access_state == AccessState::Idle
        && state.sync_state == CrossApiSyncState::Clean
        && state.output_view_provided
        && state.queue_provided
        && state.gl_context_current
        && state.can_blit_from_current_read_framebuffer
        && state.can_synchronize_gl_to_wgpu
        && state.can_create_sampled_binding_package
        && state.can_create_sampling_pipeline_package
        && state.can_submit_wgpu_commands;
    let readiness = if ready {
        FramePipelineReadiness::Ready
    } else {
        FramePipelineReadiness::NotReady
    };

    FramePipelineReadinessReport::new(
        readiness,
        BackendKind::Metal,
        PlatformKind::MacOS,
        state.target_lifecycle,
        state.ownership,
        state.initialization,
        state.access_state,
        state.sync_state,
        state.output_view_provided,
        state.queue_provided,
        state.gl_context_current,
        state.can_blit_from_current_read_framebuffer,
        state.can_synchronize_gl_to_wgpu,
        state.can_create_sampled_binding_package,
        state.can_create_sampling_pipeline_package,
        state.can_submit_wgpu_commands,
    )
}

fn validate_apple_frame_pipeline_readiness_report(
    report: &FramePipelineReadinessReport,
) -> Result<(), TextureTimeError> {
    if report.readiness != FramePipelineReadiness::Ready {
        return Err(TextureTimeError::FramePipelineUnavailable {
            backend: report.backend,
            platform: report.platform,
            reason: "private Apple frame pipeline requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private Apple frame pipeline must not enable CPU fallback",
        });
    }

    Ok(())
}

fn validate_frame_pipeline_config(config: FramePipelineConfig) -> Result<(), TextureTimeError> {
    config.validate()?;
    map_render_output_load_policy(config.output_load_policy)?;
    map_render_output_store_policy(config.output_store_policy)?;
    validate_sampling_render_target_format(config.output_format).map_err(|_| {
        TextureTimeError::InvalidFramePipelineConfig {
            reason: "frame pipeline output format is not supported",
        }
    })
}

fn evaluate_apple_surface_frame_readiness_from_state(
    state: AppleSurfaceFrameState,
) -> SurfaceFrameReadinessReport {
    let surface_format_supported =
        validate_sampling_render_target_format(state.surface_format).is_ok();
    let ready = state.frame_pipeline_ready
        && state.surface_provided
        && state.queue_provided
        && surface_format_supported
        && state.output_view_created
        && state.present_planned;
    let readiness = if ready {
        SurfaceFrameReadiness::Ready
    } else {
        SurfaceFrameReadiness::NotReady
    };

    SurfaceFrameReadinessReport::new(
        readiness,
        BackendKind::Metal,
        PlatformKind::MacOS,
        state.frame_pipeline_ready,
        state.surface_provided,
        state.queue_provided,
        state.surface_format,
        state.output_view_created,
        state.present_planned,
    )
}

fn validate_apple_surface_frame_readiness_report(
    report: &SurfaceFrameReadinessReport,
) -> Result<(), TextureTimeError> {
    if report.readiness != SurfaceFrameReadiness::Ready {
        return Err(TextureTimeError::SurfaceFrameUnavailable {
            backend: report.backend,
            platform: report.platform,
            reason: "private Apple surface frame requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private Apple surface frame must not enable CPU fallback",
        });
    }

    Ok(())
}

fn validate_surface_frame_config(config: SurfaceFrameConfig) -> Result<(), TextureTimeError> {
    config.validate()?;
    validate_frame_pipeline_config(config.frame).map_err(|_| {
        TextureTimeError::InvalidSurfaceFrameConfig {
            reason: "surface frame contains invalid private frame configuration",
        }
    })?;
    validate_sampling_render_target_format(config.surface_format).map_err(|_| {
        TextureTimeError::InvalidSurfaceFrameConfig {
            reason: "surface frame format is not supported",
        }
    })
}

fn map_surface_frame_acquisition_failure(
    failure: AppleSurfaceFrameAcquisitionFailure,
) -> TextureTimeError {
    let reason = match failure {
        AppleSurfaceFrameAcquisitionFailure::Timeout => "timeout",
        AppleSurfaceFrameAcquisitionFailure::Occluded => "occluded surface",
        AppleSurfaceFrameAcquisitionFailure::Outdated => "outdated surface",
        AppleSurfaceFrameAcquisitionFailure::Lost => "lost surface",
        AppleSurfaceFrameAcquisitionFailure::Validation => "surface validation error",
    };

    TextureTimeError::SurfaceFrameAcquisitionFailed {
        backend: BackendKind::Metal,
        reason,
    }
}

fn evaluate_apple_resource_construction_readiness_from_state(
    state: AppleResourceConstructionState,
) -> ResourceConstructionReadinessReport {
    let ready = state.backend == BackendKind::Metal
        && state.platform == PlatformKind::MacOS
        && state.descriptor_valid
        && state.interop_plan_available
        && state.hal_access_available
        && state.gl_context_current
        && state.construction_description_available
        && state.apple_iosurface_plan_available
        && state.apple_metal_texture_plan_available
        && state.apple_wgpu_wrap_preflight_available
        && state.apple_gl_target_plan_available;
    let readiness = if ready {
        ResourceConstructionReadiness::Ready
    } else {
        ResourceConstructionReadiness::NotReady
    };

    ResourceConstructionReadinessReport::new(
        readiness,
        state.backend,
        state.platform,
        state.descriptor_valid,
        state.interop_plan_available,
        state.hal_access_available,
        state.gl_context_current,
        state.construction_description_available,
        state.apple_iosurface_plan_available,
        state.apple_metal_texture_plan_available,
        state.apple_wgpu_wrap_preflight_available,
        state.apple_gl_target_plan_available,
    )
}

fn validate_apple_resource_construction_readiness_report(
    report: &ResourceConstructionReadinessReport,
) -> Result<(), TextureTimeError> {
    if report.readiness != ResourceConstructionReadiness::Ready {
        return Err(TextureTimeError::ResourceConstructionUnavailable {
            backend: report.backend,
            platform: report.platform,
            reason: "private Apple resource construction requires Ready preflight",
        });
    }

    if report.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "private Apple resource construction must not enable CPU fallback",
        });
    }

    Ok(())
}

fn validate_resource_construction_config(
    config: ResourceConstructionConfig,
) -> Result<(), TextureTimeError> {
    config.validate()
}

fn successful_resource_construction_outcome() -> ResourceConstructionOutcome {
    ResourceConstructionOutcome::completed_macos_metal()
}

fn resource_construction_failure_outcome(
    stage: ResourceConstructionStage,
) -> ResourceConstructionOutcome {
    let (final_lifecycle, final_initialization) = match stage {
        ResourceConstructionStage::AllocateNativeStorage
        | ResourceConstructionStage::CreateNativeTextureView => (
            ResourceLifecycle::Planned,
            ResourceInitialization::Uninitialized,
        ),
        ResourceConstructionStage::InitializeNativeContents => (
            ResourceLifecycle::WrappedForMetal,
            ResourceInitialization::Uninitialized,
        ),
        ResourceConstructionStage::WrapForWgpu => (
            ResourceLifecycle::WrappedForMetal,
            ResourceInitialization::Initialized,
        ),
        ResourceConstructionStage::CreateGlWriteTarget => (
            ResourceLifecycle::WrappedForWgpu,
            ResourceInitialization::Initialized,
        ),
        _ => (ResourceLifecycle::Planned, ResourceInitialization::Unknown),
    };

    ResourceConstructionOutcome::failed_macos_metal(
        stage,
        final_lifecycle,
        ResourceOwnership::TextureTimeOwned,
        final_initialization,
        CrossApiSyncState::Clean,
        AccessState::Idle,
    )
}

fn resource_construction_stage_error(
    stage: ResourceConstructionStage,
    reason: &'static str,
) -> TextureTimeError {
    TextureTimeError::ResourceConstructionFailed {
        backend: BackendKind::Metal,
        stage,
        reason,
    }
}

fn successful_surface_frame_outcome(frame_outcome: FramePipelineOutcome) -> SurfaceFrameOutcome {
    SurfaceFrameOutcome::completed_macos_metal(frame_outcome)
}

fn surface_frame_failure_after_acquisition_outcome(
    frame_outcome: Option<FramePipelineOutcome>,
    final_sync_state: CrossApiSyncState,
    final_access_state: AccessState,
) -> SurfaceFrameOutcome {
    SurfaceFrameOutcome::failed_macos_metal_after_acquisition(
        frame_outcome,
        final_sync_state,
        final_access_state,
    )
}

fn frame_pipeline_stage_error(stage: FramePipelineStage, reason: &'static str) -> TextureTimeError {
    TextureTimeError::FramePipelineFailed {
        backend: BackendKind::Metal,
        stage,
        reason,
    }
}

fn frame_pipeline_failure_outcome(
    stage: FramePipelineStage,
    gl_write_outcome: Option<GlWriteOutcome>,
    gl_to_wgpu_sync_outcome: Option<CrossApiSyncOutcome>,
    wgpu_submission_outcome: Option<WgpuCommandSubmissionOutcome>,
    final_sync_state: CrossApiSyncState,
    final_access_state: AccessState,
) -> FramePipelineOutcome {
    FramePipelineOutcome::failed_macos_metal(
        stage,
        gl_write_outcome,
        gl_to_wgpu_sync_outcome,
        wgpu_submission_outcome,
        final_sync_state,
        final_access_state,
    )
}

fn map_wgpu_sampler_filter(filter: WgpuSamplerFilter) -> wgpu::FilterMode {
    match filter {
        WgpuSamplerFilter::Nearest => wgpu::FilterMode::Nearest,
        WgpuSamplerFilter::Linear => wgpu::FilterMode::Linear,
        _ => wgpu::FilterMode::Nearest,
    }
}

fn apply_successful_gl_to_wgpu_sync_state(
    state: &mut AppleGlWriteTargetState,
) -> CrossApiSyncOutcome {
    let previous_state = state.sync_state;
    state.sync_state = CrossApiSyncState::Clean;
    CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(previous_state)
}

fn apply_gl_client_wait_result_to_sync_state(
    state: &mut AppleGlWriteTargetState,
    wait_result: AppleGlClientWaitResult,
    config: CrossApiSyncWaitConfig,
) -> Result<CrossApiSyncOutcome, TextureTimeError> {
    match wait_result {
        AppleGlClientWaitResult::AlreadySignaled | AppleGlClientWaitResult::ConditionSatisfied => {
            Ok(apply_successful_gl_to_wgpu_sync_state(state))
        }
        AppleGlClientWaitResult::TimeoutExpired => {
            Err(TextureTimeError::CrossApiSynchronizationTimedOut {
                backend: BackendKind::Metal,
                direction: CrossApiSynchronizationDirection::GlToWgpu,
                timeout_ns: config.timeout_ns,
            })
        }
        AppleGlClientWaitResult::WaitFailed => {
            Err(TextureTimeError::CrossApiSynchronizationFailed {
                backend: BackendKind::Metal,
                direction: CrossApiSynchronizationDirection::GlToWgpu,
                reason: "GL client wait failed",
            })
        }
    }
}

fn begin_gl_blit_access(
    tracker: &AccessTracker,
) -> Result<texturetime_core::GlWritePermit<'_>, TextureTimeError> {
    tracker.begin_gl_write()
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AppleGlTextureName(u32);

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl AppleGlTextureName {
    fn new(name: u32) -> Self {
        Self(name)
    }

    fn raw(self) -> u32 {
        self.0
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl fmt::Debug for AppleGlTextureName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppleGlTextureName(<private>)")
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AppleGlFramebufferName(u32);

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl AppleGlFramebufferName {
    fn new(name: u32) -> Self {
        Self(name)
    }

    fn raw(self) -> u32 {
        self.0
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl fmt::Debug for AppleGlFramebufferName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppleGlFramebufferName(<private>)")
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) struct AppleGlWriteTargetAllocation<'gl> {
    backing: super::metal::AppleWgpuTextureAllocation,
    gl: &'gl texturetime_gleam::GleamGlContext<'gl>,
    texture: AppleGlTextureName,
    framebuffer: AppleGlFramebufferName,
    width: u32,
    height: u32,
    format: TextureTimeFormat,
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
    sync_state: Cell<CrossApiSyncState>,
}

pub(crate) struct AppleWgpuReadLease<'lease, T, V = wgpu::TextureView> {
    target: &'lease T,
    view: V,
    permit: WgpuReadPermit<'lease>,
    outcome: WgpuReadLeaseOutcome,
}

pub(crate) struct AppleWgpuSampledBindingPackage<
    'lease,
    T,
    L = wgpu::BindGroupLayout,
    S = wgpu::Sampler,
    B = wgpu::BindGroup,
    V = wgpu::TextureView,
> {
    // Drop order is declaration order: the bind group is released before the
    // sampler/layout and before the read lease drops its TextureView and
    // WgpuReadPermit.
    bind_group: B,
    sampler: S,
    bind_group_layout: L,
    lease: AppleWgpuReadLease<'lease, T, V>,
    outcome: WgpuSampledBindingOutcome,
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) struct AppleWgpuSamplingPipelinePackage {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    render_pipeline: wgpu::RenderPipeline,
    color_target_format: TextureTimeFormat,
    outcome: WgpuRenderPipelineOutcome,
}

impl<T, V> fmt::Debug for AppleWgpuReadLease<'_, T, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleWgpuReadLease")
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl<'lease, T, V> AppleWgpuReadLease<'lease, T, V> {
    pub(crate) fn outcome(&self) -> WgpuReadLeaseOutcome {
        self.outcome
    }
}

impl<'lease, T> AppleWgpuReadLease<'lease, T, wgpu::TextureView> {
    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

impl<T, L, S, B, V> fmt::Debug for AppleWgpuSampledBindingPackage<'_, T, L, S, B, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleWgpuSampledBindingPackage")
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

impl<'lease, T, L, S, B, V> AppleWgpuSampledBindingPackage<'lease, T, L, S, B, V> {
    pub(crate) fn outcome(&self) -> WgpuSampledBindingOutcome {
        self.outcome
    }
}

impl<'lease, T>
    AppleWgpuSampledBindingPackage<
        'lease,
        T,
        wgpu::BindGroupLayout,
        wgpu::Sampler,
        wgpu::BindGroup,
        wgpu::TextureView,
    >
{
    pub(crate) fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }

    pub(crate) fn bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.bind_group_layout
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl fmt::Debug for AppleWgpuSamplingPipelinePackage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleWgpuSamplingPipelinePackage")
            .field("color_target_format", &self.color_target_format)
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl AppleWgpuSamplingPipelinePackage {
    pub(crate) fn outcome(&self) -> WgpuRenderPipelineOutcome {
        self.outcome
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl fmt::Debug for AppleGlWriteTargetAllocation<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleGlWriteTargetAllocation")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("texture_target", &AppleGlTextureTarget::TextureRectangle)
            .field("lifecycle", &self.lifecycle)
            .field("ownership", &self.ownership)
            .field("initialization", &self.initialization)
            .field("sync_state", &self.sync_state())
            .finish_non_exhaustive()
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl AppleGlWriteTargetAllocation<'_> {
    pub(crate) fn backing(&self) -> &super::metal::AppleWgpuTextureAllocation {
        &self.backing
    }

    pub(crate) fn backing_mut(&mut self) -> &mut super::metal::AppleWgpuTextureAllocation {
        &mut self.backing
    }

    fn sync_state(&self) -> CrossApiSyncState {
        self.sync_state.get()
    }

    fn blit_state(&self) -> AppleGlWriteTargetState {
        AppleGlWriteTargetState {
            lifecycle: self.lifecycle,
            ownership: self.ownership,
            initialization: self.initialization,
            sync_state: self.sync_state(),
        }
    }

    fn read_lease_state(&self, access_state: AccessState) -> AppleWgpuReadLeaseState {
        let backing = self.backing.read_texture_inspection();
        AppleWgpuReadLeaseState {
            target_lifecycle: self.lifecycle,
            backing_lifecycle: backing.lifecycle,
            ownership: backing.ownership,
            initialization: backing.initialization,
            access_state,
            sync_state: self.sync_state(),
            descriptor_matches: backing.descriptor_matches,
            texture_usage_allows_binding: backing.texture_usage_allows_binding,
        }
    }

    fn frame_state(
        &self,
        access_state: AccessState,
        output_view_provided: bool,
        queue_provided: bool,
        gl_context_current: bool,
    ) -> AppleFramePipelineState {
        AppleFramePipelineState {
            target_lifecycle: self.lifecycle,
            ownership: self.ownership,
            initialization: self.initialization,
            access_state,
            sync_state: self.sync_state(),
            output_view_provided,
            queue_provided,
            gl_context_current,
            can_blit_from_current_read_framebuffer: true,
            can_synchronize_gl_to_wgpu: true,
            can_create_sampled_binding_package: true,
            can_create_sampling_pipeline_package: true,
            can_submit_wgpu_commands: true,
        }
    }

    fn record_successful_blit(&mut self) -> GlWriteOutcome {
        self.sync_state
            .set(CrossApiSyncState::GlWritePendingWgpuSync);
        GlWriteOutcome::full_surface_pending_wgpu_sync()
    }

    fn record_successful_gl_to_wgpu_sync(&mut self) -> CrossApiSyncOutcome {
        let previous_state = self.sync_state();
        self.sync_state.set(CrossApiSyncState::Clean);
        CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(previous_state)
    }

    fn mark_wgpu_read_submission_pending(&self) -> CrossApiSyncState {
        let previous_state = self.sync_state();
        self.sync_state
            .set(CrossApiSyncState::WgpuReadPendingGlSync);
        previous_state
    }

    fn record_successful_wgpu_submission_completion(
        &self,
        previous_sync_state: CrossApiSyncState,
    ) -> WgpuCommandSubmissionOutcome {
        self.sync_state.set(CrossApiSyncState::Clean);
        WgpuCommandSubmissionOutcome::blocking_device_poll_success(previous_sync_state)
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl Drop for AppleGlWriteTargetAllocation<'_> {
    fn drop(&mut self) {
        // The target lifetime is tied to GleamGlContext, whose
        // CurrentGlContextToken asserts currentness for this lifetime. GL
        // object deletion remains backend-private and does not expose object
        // names publicly. This owning target deletes GL objects first while
        // the backing IOSurface/Metal/wgpu chain is still alive; after this
        // Drop body returns, the backing allocation field drops normally.
        let gl = self.gl.gl();
        gl.delete_framebuffers(&[self.framebuffer.raw()]);
        gl.delete_textures(&[self.texture.raw()]);
    }
}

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

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
mod macos_cgl {
    use core::ptr::NonNull;
    use std::ffi::c_void;

    use objc2_io_surface::IOSurfaceRef;
    use texturetime_core::{BackendKind, TextureTimeError};

    use super::AppleCglPixelFormatPlan;

    #[derive(Debug, Clone, Copy)]
    pub(super) struct CglContextObj(NonNull<c_void>);

    #[link(name = "OpenGL", kind = "framework")]
    unsafe extern "C" {
        fn CGLGetCurrentContext() -> *mut c_void;
        fn CGLTexImageIOSurface2D(
            ctx: *mut c_void,
            target: gleam::gl::GLenum,
            internal_format: gleam::gl::GLenum,
            width: gleam::gl::GLsizei,
            height: gleam::gl::GLsizei,
            format: gleam::gl::GLenum,
            ty: gleam::gl::GLenum,
            io_surface: &IOSurfaceRef,
            plane: gleam::gl::GLuint,
        ) -> gleam::gl::GLint;
    }

    pub(super) fn current_context() -> Result<CglContextObj, TextureTimeError> {
        // SAFETY: CGLGetCurrentContext reads thread-local CGL state and returns
        // either the current context pointer or null. The raw pointer is kept
        // inside this private module and is checked before use.
        let context = unsafe { CGLGetCurrentContext() };

        NonNull::new(context)
            .map(CglContextObj)
            .ok_or(TextureTimeError::GlContextUnavailable {
                reason: "CGLGetCurrentContext returned null",
            })
    }

    pub(super) fn bind_iosurface_to_texture(
        context: CglContextObj,
        target: gleam::gl::GLenum,
        pixel_format: AppleCglPixelFormatPlan,
        width: u32,
        height: u32,
        io_surface: &IOSurfaceRef,
        plane: u32,
    ) -> Result<(), TextureTimeError> {
        let width = gleam::gl::GLsizei::try_from(width).map_err(|_| {
            TextureTimeError::InvalidDescriptor {
                reason: "CGL texture width does not fit GLsizei",
            }
        })?;
        let height = gleam::gl::GLsizei::try_from(height).map_err(|_| {
            TextureTimeError::InvalidDescriptor {
                reason: "CGL texture height does not fit GLsizei",
            }
        })?;

        // Apple CGLTypes.h defines kCGLNoError as 0.
        const CGL_NO_ERROR: gleam::gl::GLint = 0;

        // SAFETY: The CGL context was obtained from CGLGetCurrentContext and
        // checked for null. The IOSurface reference is retained by the
        // AppleWgpuTextureAllocation resource chain borrowed by the caller and
        // outlives this call. The pixel format plan was derived from the
        // texturetime descriptor, dimensions were range-checked, and plane is
        // fixed to 0 for the single-plane IOSurface plan.
        let result = unsafe {
            CGLTexImageIOSurface2D(
                context.0.as_ptr(),
                target,
                pixel_format.internal_format,
                width,
                height,
                pixel_format.format,
                pixel_format.ty,
                io_surface,
                plane,
            )
        };

        if result == CGL_NO_ERROR {
            Ok(())
        } else {
            Err(TextureTimeError::GlResourceCreationFailed {
                backend: BackendKind::Metal,
                resource: "CGL IOSurface texture binding",
                reason: "CGLTexImageIOSurface2D returned an error",
            })
        }
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
struct GlBindingStateRestore<'gl> {
    gl: &'gl dyn gleam::gl::Gl,
    framebuffer_binding: u32,
    texture_rectangle_binding: u32,
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl<'gl> GlBindingStateRestore<'gl> {
    fn capture(gl: &'gl dyn gleam::gl::Gl) -> Result<Self, TextureTimeError> {
        Ok(Self {
            gl,
            framebuffer_binding: read_non_negative_gl_binding(
                gl,
                gleam::gl::FRAMEBUFFER_BINDING,
                "current framebuffer binding must be non-negative",
            )?,
            texture_rectangle_binding: read_non_negative_gl_binding(
                gl,
                gleam::gl::TEXTURE_BINDING_RECTANGLE,
                "current texture rectangle binding must be non-negative",
            )?,
        })
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl Drop for GlBindingStateRestore<'_> {
    fn drop(&mut self) {
        self.gl
            .bind_framebuffer(gleam::gl::FRAMEBUFFER, self.framebuffer_binding);
        self.gl
            .bind_texture(gleam::gl::TEXTURE_RECTANGLE, self.texture_rectangle_binding);
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
// OpenGL 3.0 GL_DRAW_FRAMEBUFFER. gleam 0.15 does not expose this split target
// consistently across source-generated bindings.
const GL_DRAW_FRAMEBUFFER: gleam::gl::GLenum = 0x8CA9;
#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
// OpenGL 3.0 GL_READ_FRAMEBUFFER.
const GL_READ_FRAMEBUFFER: gleam::gl::GLenum = 0x8CA8;
#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
// OpenGL 3.0 GL_DRAW_FRAMEBUFFER_BINDING.
const GL_DRAW_FRAMEBUFFER_BINDING: gleam::gl::GLenum = 0x8CA6;
#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
// OpenGL 3.0 GL_READ_FRAMEBUFFER_BINDING.
const GL_READ_FRAMEBUFFER_BINDING: gleam::gl::GLenum = 0x8CAA;
#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
// OpenGL GL_COLOR_BUFFER_BIT.
const GL_COLOR_BUFFER_BIT: gleam::gl::GLbitfield = 0x0000_4000;
#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
// OpenGL GL_NO_ERROR.
const GL_NO_ERROR: gleam::gl::GLenum = 0;
#[cfg(feature = "apple-gl-gleam")]
// OpenGL 3.2 GL_SYNC_GPU_COMMANDS_COMPLETE.
const GL_SYNC_GPU_COMMANDS_COMPLETE: gleam::gl::GLenum = 0x9117;
#[cfg(feature = "apple-gl-gleam")]
// OpenGL 3.2 GL_SYNC_FLUSH_COMMANDS_BIT. Used only as a client-wait flag,
// not as a standalone flush call.
const GL_SYNC_FLUSH_COMMANDS_BIT: gleam::gl::GLbitfield = 0x0000_0001;
#[cfg(feature = "apple-gl-gleam")]
// OpenGL 3.2 GL_ALREADY_SIGNALED.
const GL_ALREADY_SIGNALED: gleam::gl::GLenum = 0x911A;
#[cfg(feature = "apple-gl-gleam")]
// OpenGL 3.2 GL_TIMEOUT_EXPIRED.
const GL_TIMEOUT_EXPIRED: gleam::gl::GLenum = 0x911B;
#[cfg(feature = "apple-gl-gleam")]
// OpenGL 3.2 GL_CONDITION_SATISFIED.
const GL_CONDITION_SATISFIED: gleam::gl::GLenum = 0x911C;
#[cfg(feature = "apple-gl-gleam")]
// OpenGL 3.2 GL_WAIT_FAILED.
const GL_WAIT_FAILED: gleam::gl::GLenum = 0x911D;

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
struct GlFramebufferBindingRestore<'gl> {
    gl: &'gl dyn gleam::gl::Gl,
    draw_framebuffer_binding: u32,
    read_framebuffer_binding: u32,
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl<'gl> GlFramebufferBindingRestore<'gl> {
    fn capture(gl: &'gl dyn gleam::gl::Gl) -> Result<Self, TextureTimeError> {
        Ok(Self {
            gl,
            draw_framebuffer_binding: read_non_negative_gl_binding(
                gl,
                GL_DRAW_FRAMEBUFFER_BINDING,
                "current draw framebuffer binding must be non-negative",
            )?,
            read_framebuffer_binding: read_non_negative_gl_binding(
                gl,
                GL_READ_FRAMEBUFFER_BINDING,
                "current read framebuffer binding must be non-negative",
            )?,
        })
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl Drop for GlFramebufferBindingRestore<'_> {
    fn drop(&mut self) {
        self.gl
            .bind_framebuffer(GL_DRAW_FRAMEBUFFER, self.draw_framebuffer_binding);
        self.gl
            .bind_framebuffer(GL_READ_FRAMEBUFFER, self.read_framebuffer_binding);
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn read_non_negative_gl_binding(
    gl: &dyn gleam::gl::Gl,
    name: gleam::gl::GLenum,
    reason: &'static str,
) -> Result<u32, TextureTimeError> {
    let mut value = [0_i32];
    // SAFETY: `value` is a valid one-element GLint output slice, and the
    // queried binding names used by callers each return exactly one integer.
    unsafe {
        gl.get_integer_v(name, &mut value);
    }

    u32::try_from(value[0]).map_err(|_| TextureTimeError::GlResourceCreationFailed {
        backend: BackendKind::Metal,
        resource: "GL binding state",
        reason,
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn target_extent_as_gl_rect(
    width: u32,
    height: u32,
) -> Result<(gleam::gl::GLint, gleam::gl::GLint), TextureTimeError> {
    let width =
        gleam::gl::GLint::try_from(width).map_err(|_| TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "GL target width does not fit GLint",
        })?;
    let height =
        gleam::gl::GLint::try_from(height).map_err(|_| TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "GL target height does not fit GLint",
        })?;

    Ok((width, height))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn check_gl_blit_error(gl: &dyn gleam::gl::Gl) -> Result<(), TextureTimeError> {
    let error = gl.get_error();
    if error == GL_NO_ERROR {
        Ok(())
    } else {
        Err(TextureTimeError::GlWriteFailed {
            backend: BackendKind::Metal,
            operation: "glBlitFramebuffer",
            reason: "OpenGL error after blit",
        })
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn check_gl_sync_error(
    gl: &dyn gleam::gl::Gl,
    reason: &'static str,
) -> Result<(), TextureTimeError> {
    let error = gl.get_error();
    if error == GL_NO_ERROR {
        Ok(())
    } else {
        Err(TextureTimeError::CrossApiSynchronizationFailed {
            backend: BackendKind::Metal,
            direction: CrossApiSynchronizationDirection::GlToWgpu,
            reason,
        })
    }
}

#[cfg(feature = "apple-gl-gleam")]
fn map_gl_client_wait_result(status: gleam::gl::GLenum) -> AppleGlClientWaitResult {
    match status {
        GL_ALREADY_SIGNALED => AppleGlClientWaitResult::AlreadySignaled,
        GL_CONDITION_SATISFIED => AppleGlClientWaitResult::ConditionSatisfied,
        GL_TIMEOUT_EXPIRED => AppleGlClientWaitResult::TimeoutExpired,
        GL_WAIT_FAILED => AppleGlClientWaitResult::WaitFailed,
        _ => AppleGlClientWaitResult::WaitFailed,
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn delete_macos_gl_sync(gl: &dyn gleam::gl::Gl, sync: gleam::gl::GLsync) {
    // glDeleteSync has no direct Rust Result path through gleam. Any GL error
    // remains backend-private and does not affect the fact that a successful
    // wait is the only state transition proof.
    gl.delete_sync(sync);
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn wait_for_macos_gl_fence(
    gl: &dyn gleam::gl::Gl,
    config: CrossApiSyncWaitConfig,
) -> Result<(), TextureTimeError> {
    let sync = gl.fence_sync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
    if sync.is_null() {
        let _ = gl.get_error();
        return Err(TextureTimeError::CrossApiSynchronizationFailed {
            backend: BackendKind::Metal,
            direction: CrossApiSynchronizationDirection::GlToWgpu,
            reason: "glFenceSync returned null",
        });
    }

    if let Err(error) = check_gl_sync_error(gl, "OpenGL error after glFenceSync") {
        delete_macos_gl_sync(gl, sync);
        return Err(error);
    }

    let wait_status = gl.client_wait_sync(sync, GL_SYNC_FLUSH_COMMANDS_BIT, config.timeout_ns);
    if let Err(error) = check_gl_sync_error(gl, "OpenGL error after glClientWaitSync") {
        delete_macos_gl_sync(gl, sync);
        return Err(error);
    }

    let result = apply_gl_client_wait_result_to_sync_state(
        &mut AppleGlWriteTargetState::pending_wgpu_sync(),
        map_gl_client_wait_result(wait_status),
        config,
    )
    .map(|_| ());
    delete_macos_gl_sync(gl, sync);
    result
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn generated_name(names: Vec<u32>, resource: &'static str) -> Result<u32, TextureTimeError> {
    match names.first().copied() {
        Some(name) if name != 0 => Ok(name),
        _ => Err(TextureTimeError::GlResourceCreationFailed {
            backend: BackendKind::Metal,
            resource,
            reason: "gleam returned no object name",
        }),
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn configure_texture_rectangle(gl: &dyn gleam::gl::Gl) {
    gl.tex_parameter_i(
        gleam::gl::TEXTURE_RECTANGLE,
        gleam::gl::TEXTURE_MIN_FILTER,
        gleam::gl::LINEAR as i32,
    );
    gl.tex_parameter_i(
        gleam::gl::TEXTURE_RECTANGLE,
        gleam::gl::TEXTURE_MAG_FILTER,
        gleam::gl::LINEAR as i32,
    );
    gl.tex_parameter_i(
        gleam::gl::TEXTURE_RECTANGLE,
        gleam::gl::TEXTURE_WRAP_S,
        gleam::gl::CLAMP_TO_EDGE as i32,
    );
    gl.tex_parameter_i(
        gleam::gl::TEXTURE_RECTANGLE,
        gleam::gl::TEXTURE_WRAP_T,
        gleam::gl::CLAMP_TO_EDGE as i32,
    );
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn delete_texture_name(gl: &dyn gleam::gl::Gl, texture: AppleGlTextureName) {
    gl.delete_textures(&[texture.raw()]);
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn delete_framebuffer_name(gl: &dyn gleam::gl::Gl, framebuffer: AppleGlFramebufferName) {
    gl.delete_framebuffers(&[framebuffer.raw()]);
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_macos_cgl_write_target_with_gleam<'gl>(
    backing: super::metal::AppleWgpuTextureAllocation,
    gl_context: &'gl texturetime_gleam::GleamGlContext<'gl>,
    tracker: Option<&AccessTracker>,
) -> Result<AppleGlWriteTargetAllocation<'gl>, TextureTimeError> {
    let report = evaluate_apple_gl_write_target_readiness_with_gleam(
        &backing,
        gl_context,
        PlatformKind::MacOS,
        tracker,
    );
    if report.readiness != GlWriteTargetReadiness::Ready {
        return Err(TextureTimeError::GlWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "macOS CGL write target creation requires Ready preflight",
        });
    }

    let recipe = describe_apple_gl_write_target_recipe(&backing, PlatformKind::MacOS)?;
    if recipe.binding_path != AppleGlBindingPath::MacOsCglTexImageIoSurface2D
        || recipe.texture_target != AppleGlTextureTarget::TextureRectangle
    {
        return Err(TextureTimeError::GlWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "macOS CGL write target creation requires the CGL IOSurface rectangle path",
        });
    }

    let cgl_context = macos_cgl::current_context()?;
    let pixel_format = plan_cgl_pixel_format(recipe.format)?;
    let gl = gl_context.gl();
    let _restore = GlBindingStateRestore::capture(gl)?;

    let texture = AppleGlTextureName::new(generated_name(gl.gen_textures(1), "texture")?);
    gl.bind_texture(gleam::gl::TEXTURE_RECTANGLE, texture.raw());
    configure_texture_rectangle(gl);

    if let Err(error) = macos_cgl::bind_iosurface_to_texture(
        cgl_context,
        gleam::gl::TEXTURE_RECTANGLE,
        pixel_format,
        recipe.width,
        recipe.height,
        backing.iosurface_for_cgl_binding(),
        0,
    ) {
        delete_texture_name(gl, texture);
        return Err(error);
    }

    let framebuffer = match generated_name(gl.gen_framebuffers(1), "framebuffer")
        .map(AppleGlFramebufferName::new)
    {
        Ok(framebuffer) => framebuffer,
        Err(error) => {
            delete_texture_name(gl, texture);
            return Err(error);
        }
    };
    gl.bind_framebuffer(gleam::gl::FRAMEBUFFER, framebuffer.raw());
    gl.framebuffer_texture_2d(
        gleam::gl::FRAMEBUFFER,
        gleam::gl::COLOR_ATTACHMENT0,
        gleam::gl::TEXTURE_RECTANGLE,
        texture.raw(),
        0,
    );

    let framebuffer_status = gl.check_frame_buffer_status(gleam::gl::FRAMEBUFFER);
    if let Err(error) = validate_framebuffer_status(framebuffer_status) {
        delete_framebuffer_name(gl, framebuffer);
        delete_texture_name(gl, texture);
        return Err(error);
    }

    Ok(AppleGlWriteTargetAllocation {
        backing,
        gl: gl_context,
        texture,
        framebuffer,
        width: recipe.width,
        height: recipe.height,
        format: recipe.format,
        lifecycle: ResourceLifecycle::WrappedForGl,
        ownership: ResourceOwnership::TextureTimeOwned,
        initialization: ResourceInitialization::Initialized,
        sync_state: Cell::new(CrossApiSyncState::Clean),
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn blit_current_read_framebuffer_to_macos_cgl_target(
    target: &mut AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    source_rect: GlRect,
    filter: GlBlitFilter,
) -> Result<GlWriteOutcome, TextureTimeError> {
    validate_gl_blit_preconditions(target.blit_state(), source_rect)?;
    let (dst_x1, dst_y1) = target_extent_as_gl_rect(target.width, target.height)?;

    {
        let _permit = begin_gl_blit_access(tracker)?;
        let _cgl_context = macos_cgl::current_context()?;
        let gl = target.gl.gl();
        let _restore = GlFramebufferBindingRestore::capture(gl)?;

        gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, target.framebuffer.raw());
        gl.blit_framebuffer(
            source_rect.x0,
            source_rect.y0,
            source_rect.x1,
            source_rect.y1,
            0,
            0,
            dst_x1,
            dst_y1,
            GL_COLOR_BUFFER_BIT,
            map_gl_blit_filter(filter),
        );
        check_gl_blit_error(gl)?;
    }

    Ok(target.record_successful_blit())
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn synchronize_macos_gl_write_for_wgpu_read(
    target: &mut AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    config: CrossApiSyncWaitConfig,
) -> Result<CrossApiSyncOutcome, TextureTimeError> {
    validate_gl_to_wgpu_sync_preconditions(target.blit_state(), tracker, config)?;

    {
        let _cgl_context = macos_cgl::current_context()?;
        let gl = target.gl.gl();
        wait_for_macos_gl_fence(gl, config)?;
    }

    Ok(target.record_successful_gl_to_wgpu_sync())
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn evaluate_private_wgpu_read_lease_readiness_for_macos_target(
    target: &AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
) -> WgpuReadLeaseReadinessReport {
    evaluate_apple_wgpu_read_lease_readiness_from_state(target.read_lease_state(tracker.state()))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn begin_private_wgpu_read_lease_for_macos_target<'lease, 'gl>(
    target: &'lease AppleGlWriteTargetAllocation<'gl>,
    tracker: &'lease AccessTracker,
) -> Result<AppleWgpuReadLease<'lease, AppleGlWriteTargetAllocation<'gl>>, TextureTimeError> {
    let state = target.read_lease_state(tracker.state());
    validate_apple_wgpu_read_lease_preconditions(state)?;
    let permit = begin_wgpu_read_lease_access(tracker)?;
    let view = super::metal::create_private_sampled_texture_view(target.backing())?;

    Ok(AppleWgpuReadLease {
        target,
        view,
        permit,
        outcome: successful_wgpu_read_lease_outcome(),
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn evaluate_private_sampled_binding_readiness_for_macos_target(
    target: &AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    _sampler_plan: WgpuSamplerPlan,
) -> WgpuSampledBindingReadinessReport {
    let read_lease_report =
        evaluate_private_wgpu_read_lease_readiness_for_macos_target(target, tracker);
    evaluate_apple_wgpu_sampled_binding_readiness_from_state(AppleWgpuSampledBindingState {
        read_lease: target.read_lease_state(tracker.state()),
        read_lease_ready: read_lease_report.readiness == WgpuReadLeaseReadiness::Ready,
        sampler_planned: true,
        bind_group_layout_planned: true,
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampled_bind_group_layout(
    adapter: &crate::Wgpu29Adapter<'_>,
    plan: &Wgpu29SampledBindGroupLayoutPlan,
) -> Result<wgpu::BindGroupLayout, TextureTimeError> {
    if plan.texture_binding != 0 || plan.sampler_binding != 1 {
        return Err(TextureTimeError::WgpuBindGroupCreationFailed {
            backend: BackendKind::Metal,
            resource: "BindGroupLayout",
            reason:
                "Phase 18 sampled binding layout requires texture binding 0 and sampler binding 1",
        });
    }

    let entries = [
        wgpu::BindGroupLayoutEntry {
            binding: plan.texture_binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: plan.sampler_binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ];

    Ok(adapter
        .device()
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texturetime private sampled bind group layout"),
            entries: &entries,
        }))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampler(
    adapter: &crate::Wgpu29Adapter<'_>,
    plan: WgpuSamplerPlan,
) -> Result<wgpu::Sampler, TextureTimeError> {
    Ok(adapter.device().create_sampler(&wgpu::SamplerDescriptor {
        label: Some("texturetime private nearest sampled sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: map_wgpu_sampler_filter(plan.mag_filter),
        min_filter: map_wgpu_sampler_filter(plan.min_filter),
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        lod_min_clamp: 0.0,
        lod_max_clamp: 0.0,
        compare: None,
        anisotropy_clamp: 1,
        border_color: None,
    }))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn create_private_sampled_bind_group(
    adapter: &crate::Wgpu29Adapter<'_>,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    plan: &Wgpu29SampledBindGroupLayoutPlan,
) -> Result<wgpu::BindGroup, TextureTimeError> {
    if plan.texture_binding != 0 || plan.sampler_binding != 1 {
        return Err(TextureTimeError::WgpuBindGroupCreationFailed {
            backend: BackendKind::Metal,
            resource: "BindGroup",
            reason: "Phase 18 sampled bind group requires texture binding 0 and sampler binding 1",
        });
    }

    let entries = [
        wgpu::BindGroupEntry {
            binding: plan.texture_binding,
            resource: wgpu::BindingResource::TextureView(view),
        },
        wgpu::BindGroupEntry {
            binding: plan.sampler_binding,
            resource: wgpu::BindingResource::Sampler(sampler),
        },
    ];

    Ok(adapter
        .device()
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("texturetime private sampled bind group"),
            layout,
            entries: &entries,
        }))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampled_binding_package_for_macos_target<'lease, 'gl>(
    adapter: &crate::Wgpu29Adapter<'_>,
    target: &'lease AppleGlWriteTargetAllocation<'gl>,
    tracker: &'lease AccessTracker,
    sampler_plan: WgpuSamplerPlan,
) -> Result<
    AppleWgpuSampledBindingPackage<'lease, AppleGlWriteTargetAllocation<'gl>>,
    TextureTimeError,
> {
    let report =
        evaluate_private_sampled_binding_readiness_for_macos_target(target, tracker, sampler_plan);
    validate_apple_wgpu_sampled_binding_readiness_report(&report)?;
    let layout_plan = Wgpu29SampledBindGroupLayoutPlan::default();
    validate_apple_wgpu_sampled_binding_preconditions(AppleWgpuSampledBindingState {
        read_lease: target.read_lease_state(tracker.state()),
        read_lease_ready: report.read_lease_ready,
        sampler_planned: report.sampler_planned,
        bind_group_layout_planned: report.bind_group_layout_planned,
    })?;

    let lease = begin_private_wgpu_read_lease_for_macos_target(target, tracker)?;
    let bind_group_layout = create_private_sampled_bind_group_layout(adapter, &layout_plan)?;
    let sampler = create_private_sampler(adapter, sampler_plan)?;
    let bind_group = create_private_sampled_bind_group(
        adapter,
        &bind_group_layout,
        &sampler,
        lease.view(),
        &layout_plan,
    )?;

    Ok(AppleWgpuSampledBindingPackage {
        bind_group,
        sampler,
        bind_group_layout,
        lease,
        outcome: successful_sampled_binding_outcome(sampler_plan),
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampling_shader_module(
    adapter: &crate::Wgpu29Adapter<'_>,
) -> Result<wgpu::ShaderModule, TextureTimeError> {
    Ok(adapter
        .device()
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("texturetime private sampled texture shader"),
            source: wgpu::ShaderSource::Wgsl(PRIVATE_SAMPLING_SHADER_WGSL.into()),
        }))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampling_pipeline_layout(
    adapter: &crate::Wgpu29Adapter<'_>,
    sampled_layout: &wgpu::BindGroupLayout,
    plan: &Wgpu29SamplingPipelineLayoutPlan,
) -> Result<wgpu::PipelineLayout, TextureTimeError> {
    validate_sampling_pipeline_layout_plan(plan)?;

    let bind_group_layouts = [Some(sampled_layout)];
    Ok(adapter
        .device()
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("texturetime private sampled pipeline layout"),
            bind_group_layouts: &bind_group_layouts,
            immediate_size: 0,
        }))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampling_render_pipeline(
    adapter: &crate::Wgpu29Adapter<'_>,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    plan: &Wgpu29SamplingRenderPipelinePlan,
) -> Result<wgpu::RenderPipeline, TextureTimeError> {
    validate_sampling_render_pipeline_plan(plan)?;

    let color_targets = [Some(wgpu::ColorTargetState {
        format: crate::map_texture_format(plan.color_target_format),
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })];

    Ok(adapter
        .device()
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("texturetime private sampled render pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_targets,
            }),
            multiview_mask: None,
            cache: None,
        }))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn create_private_sampling_pipeline_package_for_macos_target(
    adapter: &crate::Wgpu29Adapter<'_>,
    sampled_layout: &wgpu::BindGroupLayout,
    color_target_format: TextureTimeFormat,
) -> Result<AppleWgpuSamplingPipelinePackage, TextureTimeError> {
    let state = AppleWgpuSamplingPipelineState::ready(color_target_format);
    let report = evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(state);
    validate_apple_wgpu_sampling_pipeline_readiness_report(&report)?;

    let layout_plan = Wgpu29SamplingPipelineLayoutPlan::default();
    let render_pipeline_plan = Wgpu29SamplingRenderPipelinePlan::new(color_target_format);
    let shader = create_private_sampling_shader_module(adapter)?;
    let pipeline_layout =
        create_private_sampling_pipeline_layout(adapter, sampled_layout, &layout_plan)?;
    let render_pipeline = create_private_sampling_render_pipeline(
        adapter,
        &shader,
        &pipeline_layout,
        &render_pipeline_plan,
    )?;

    Ok(AppleWgpuSamplingPipelinePackage {
        shader,
        pipeline_layout,
        render_pipeline,
        color_target_format,
        outcome: successful_sampling_pipeline_outcome(&render_pipeline_plan),
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn encode_private_sampled_texture_render_pass_for_macos_target<T>(
    encoder: &mut wgpu::CommandEncoder,
    output_view: &wgpu::TextureView,
    binding_package: &AppleWgpuSampledBindingPackage<
        '_,
        T,
        wgpu::BindGroupLayout,
        wgpu::Sampler,
        wgpu::BindGroup,
        wgpu::TextureView,
    >,
    pipeline_package: &AppleWgpuSamplingPipelinePackage,
    target_plan: Wgpu29RenderTargetPlan,
) -> Result<WgpuRenderPassEncodingOutcome, TextureTimeError> {
    validate_render_pass_package_contract(
        binding_package.outcome(),
        pipeline_package.outcome,
        &target_plan,
    )?;

    let load = map_render_output_load_policy(target_plan.load_policy)?;
    let store = map_render_output_store_policy(target_plan.store_policy)?;
    let color_attachments = [Some(wgpu::RenderPassColorAttachment {
        view: output_view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load, store },
    })];

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("texturetime private sampled render pass"),
            color_attachments: &color_attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline_package.render_pipeline);
        pass.set_bind_group(
            PRIVATE_SAMPLED_BIND_GROUP_INDEX,
            binding_package.bind_group(),
            &[],
        );
        pass.draw(
            PRIVATE_FULLSCREEN_TRIANGLE_VERTEX_START..PRIVATE_FULLSCREEN_TRIANGLE_VERTEX_END,
            PRIVATE_FULLSCREEN_TRIANGLE_INSTANCE_START..PRIVATE_FULLSCREEN_TRIANGLE_INSTANCE_END,
        );
    }

    Ok(successful_render_pass_encoding_outcome())
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn submit_private_sampled_render_pass_for_macos_target<T>(
    adapter: &crate::Wgpu29Adapter<'_>,
    queue: &wgpu::Queue,
    output_view: &wgpu::TextureView,
    binding_package: &AppleWgpuSampledBindingPackage<
        '_,
        T,
        wgpu::BindGroupLayout,
        wgpu::Sampler,
        wgpu::BindGroup,
        wgpu::TextureView,
    >,
    pipeline_package: &AppleWgpuSamplingPipelinePackage,
    target: &AppleGlWriteTargetAllocation<'_>,
    target_plan: Wgpu29RenderTargetPlan,
    wait_config: WgpuSubmissionWaitConfig,
) -> Result<WgpuCommandSubmissionOutcome, TextureTimeError> {
    validate_wgpu_submission_wait_config(wait_config)?;
    if target.sync_state() != CrossApiSyncState::Clean {
        return Err(TextureTimeError::WgpuCommandSubmissionUnavailable {
            backend: BackendKind::Metal,
            reason: "private command submission requires Clean synchronization state",
        });
    }

    let mut encoder = adapter
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("texturetime private sampled render pass encoder"),
        });

    let render_pass_outcome = encode_private_sampled_texture_render_pass_for_macos_target(
        &mut encoder,
        output_view,
        binding_package,
        pipeline_package,
        target_plan,
    )?;
    validate_wgpu_command_submission_contract(
        target.sync_state(),
        binding_package.outcome(),
        pipeline_package.outcome,
        render_pass_outcome,
    )?;

    let command_buffer = encoder.finish();
    let previous_sync_state = target.mark_wgpu_read_submission_pending();
    let submission_index = queue.submit(Some(command_buffer));
    let timeout = std::time::Duration::from_nanos(wait_config.timeout_ns);
    let poll_result = adapter.device().poll(wgpu::PollType::Wait {
        submission_index: Some(submission_index),
        timeout: Some(timeout),
    });

    match poll_result {
        Ok(status) if status.wait_finished() => {
            Ok(target.record_successful_wgpu_submission_completion(previous_sync_state))
        }
        Ok(_) => Err(TextureTimeError::WgpuCommandCompletionFailed {
            backend: BackendKind::Metal,
            reason: "device poll returned without completion proof",
        }),
        Err(wgpu::PollError::Timeout) => Err(TextureTimeError::WgpuCommandSubmissionTimedOut {
            backend: BackendKind::Metal,
            timeout_ns: wait_config.timeout_ns,
        }),
        Err(_) => Err(TextureTimeError::WgpuCommandCompletionFailed {
            backend: BackendKind::Metal,
            reason: "device poll failed",
        }),
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn evaluate_private_macos_apple_frame_pipeline_readiness(
    target: &AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    output_view_provided: bool,
    queue_provided: bool,
    gl_context_current: bool,
) -> FramePipelineReadinessReport {
    evaluate_apple_frame_pipeline_readiness_from_state(target.frame_state(
        tracker.state(),
        output_view_provided,
        queue_provided,
        gl_context_current,
    ))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn run_private_macos_apple_frame_pipeline(
    adapter: &crate::Wgpu29Adapter<'_>,
    queue: &wgpu::Queue,
    output_view: &wgpu::TextureView,
    target: &mut AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    config: FramePipelineConfig,
) -> Result<FramePipelineOutcome, TextureTimeError> {
    validate_frame_pipeline_config(config)?;
    let report = evaluate_apple_frame_pipeline_readiness_from_state(target.frame_state(
        tracker.state(),
        true,
        true,
        true,
    ));
    validate_apple_frame_pipeline_readiness_report(&report)?;

    let gl_write_outcome = blit_current_read_framebuffer_to_macos_cgl_target(
        target,
        tracker,
        config.gl_source_rect,
        config.gl_filter,
    )
    .map_err(|_| {
        frame_pipeline_stage_error(
            FramePipelineStage::GlProducerBlit,
            "GL producer blit failed",
        )
    })?;
    if target.sync_state() != CrossApiSyncState::GlWritePendingWgpuSync {
        return Err(frame_pipeline_stage_error(
            FramePipelineStage::GlProducerBlit,
            "GL producer blit did not mark pending wgpu synchronization",
        ));
    }

    let gl_to_wgpu_sync_outcome =
        synchronize_macos_gl_write_for_wgpu_read(target, tracker, config.gl_to_wgpu_sync_wait)
            .map_err(|_| {
                frame_pipeline_stage_error(
                    FramePipelineStage::GlToWgpuSynchronization,
                    "GL-to-wgpu synchronization failed",
                )
            })?;
    if target.sync_state() != CrossApiSyncState::Clean {
        return Err(frame_pipeline_stage_error(
            FramePipelineStage::GlToWgpuSynchronization,
            "GL-to-wgpu synchronization did not return the resource to Clean",
        ));
    }

    let binding_package = create_private_sampled_binding_package_for_macos_target(
        adapter,
        target,
        tracker,
        config.sampler_plan,
    )
    .map_err(|_| {
        frame_pipeline_stage_error(
            FramePipelineStage::SampledBindingPackage,
            "sampled binding package creation failed",
        )
    })?;
    let pipeline_package = create_private_sampling_pipeline_package_for_macos_target(
        adapter,
        binding_package.bind_group_layout(),
        config.output_format,
    )
    .map_err(|_| {
        frame_pipeline_stage_error(
            FramePipelineStage::SamplingPipelinePackage,
            "sampling pipeline package creation failed",
        )
    })?;
    let target_plan = Wgpu29RenderTargetPlan {
        format: config.output_format,
        load_policy: config.output_load_policy,
        store_policy: config.output_store_policy,
    };
    let wgpu_submission_outcome = submit_private_sampled_render_pass_for_macos_target(
        adapter,
        queue,
        output_view,
        &binding_package,
        &pipeline_package,
        target,
        target_plan,
        config.wgpu_submission_wait,
    )
    .map_err(|_| {
        frame_pipeline_stage_error(
            FramePipelineStage::WgpuSubmission,
            "private wgpu command submission failed",
        )
    })?;
    if target.sync_state() != CrossApiSyncState::Clean {
        return Err(frame_pipeline_stage_error(
            FramePipelineStage::WgpuSubmission,
            "private wgpu submission did not return the resource to Clean",
        ));
    }

    drop(pipeline_package);
    drop(binding_package);
    if tracker.state() != AccessState::Idle {
        return Err(frame_pipeline_stage_error(
            FramePipelineStage::WgpuSubmission,
            "sampled binding package did not release WgpuReading access",
        ));
    }

    Ok(FramePipelineOutcome::completed_macos_metal(
        gl_write_outcome,
        gl_to_wgpu_sync_outcome,
        wgpu_submission_outcome,
    ))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn evaluate_private_macos_apple_surface_frame_readiness(
    target: &AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    config: SurfaceFrameConfig,
    surface_provided: bool,
    queue_provided: bool,
    output_view_created: bool,
    present_planned: bool,
) -> SurfaceFrameReadinessReport {
    let frame_report = evaluate_private_macos_apple_frame_pipeline_readiness(
        target,
        tracker,
        output_view_created,
        queue_provided,
        true,
    );
    evaluate_apple_surface_frame_readiness_from_state(AppleSurfaceFrameState {
        frame_pipeline_ready: frame_report.readiness == FramePipelineReadiness::Ready,
        surface_provided,
        queue_provided,
        surface_format: config.surface_format,
        output_view_created,
        present_planned,
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn run_private_macos_apple_surface_frame(
    adapter: &crate::Wgpu29Adapter<'_>,
    surface: &wgpu::Surface<'_>,
    queue: &wgpu::Queue,
    target: &mut AppleGlWriteTargetAllocation<'_>,
    tracker: &AccessTracker,
    config: SurfaceFrameConfig,
) -> Result<SurfaceFrameOutcome, TextureTimeError> {
    validate_surface_frame_config(config)?;
    let frame_report =
        evaluate_private_macos_apple_frame_pipeline_readiness(target, tracker, true, true, true);
    validate_apple_frame_pipeline_readiness_report(&frame_report)?;
    let surface_report =
        evaluate_apple_surface_frame_readiness_from_state(AppleSurfaceFrameState {
            frame_pipeline_ready: frame_report.readiness == FramePipelineReadiness::Ready,
            surface_provided: true,
            queue_provided: true,
            surface_format: config.surface_format,
            output_view_created: true,
            present_planned: true,
        });
    validate_apple_surface_frame_readiness_report(&surface_report)?;

    let surface_texture = match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(surface_texture)
        | wgpu::CurrentSurfaceTexture::Suboptimal(surface_texture) => surface_texture,
        wgpu::CurrentSurfaceTexture::Timeout => {
            return Err(map_surface_frame_acquisition_failure(
                AppleSurfaceFrameAcquisitionFailure::Timeout,
            ));
        }
        wgpu::CurrentSurfaceTexture::Occluded => {
            return Err(map_surface_frame_acquisition_failure(
                AppleSurfaceFrameAcquisitionFailure::Occluded,
            ));
        }
        wgpu::CurrentSurfaceTexture::Outdated => {
            return Err(map_surface_frame_acquisition_failure(
                AppleSurfaceFrameAcquisitionFailure::Outdated,
            ));
        }
        wgpu::CurrentSurfaceTexture::Lost => {
            return Err(map_surface_frame_acquisition_failure(
                AppleSurfaceFrameAcquisitionFailure::Lost,
            ));
        }
        wgpu::CurrentSurfaceTexture::Validation => {
            return Err(map_surface_frame_acquisition_failure(
                AppleSurfaceFrameAcquisitionFailure::Validation,
            ));
        }
    };
    let output_view = surface_texture
        .texture
        .create_view(&wgpu::TextureViewDescriptor {
            label: Some("texturetime private surface frame output view"),
            ..Default::default()
        });
    let frame_outcome = match run_private_macos_apple_frame_pipeline(
        adapter,
        queue,
        &output_view,
        target,
        tracker,
        config.frame,
    ) {
        Ok(outcome) => outcome,
        Err(error) => {
            drop(output_view);
            drop(surface_texture);
            return Err(error);
        }
    };
    if !frame_outcome.completed {
        drop(output_view);
        drop(surface_texture);
        return Err(TextureTimeError::SurfaceFrameUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            reason: "private Apple frame pipeline did not complete",
        });
    }
    if frame_outcome.final_sync_state != CrossApiSyncState::Clean {
        drop(output_view);
        drop(surface_texture);
        return Err(TextureTimeError::SurfaceFrameUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            reason: "private Apple frame pipeline did not finish Clean",
        });
    }
    if frame_outcome.final_access_state != AccessState::Idle {
        drop(output_view);
        drop(surface_texture);
        return Err(TextureTimeError::SurfaceFrameUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            reason: "private Apple frame pipeline did not release access",
        });
    }

    drop(output_view);
    surface_texture.present();
    Ok(successful_surface_frame_outcome(frame_outcome))
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
fn resource_construction_state_from_build_plan(
    plan: &crate::Wgpu29BuildPlan,
    gl_context_current: bool,
) -> AppleResourceConstructionState {
    let descriptor_valid = plan.descriptor.validate().is_ok();
    let interop_plan_available = plan.interop.backend == BackendKind::Metal
        && plan.interop.platform == PlatformKind::MacOS
        && plan.interop.path == InteropPath::MetalIoSurface;
    let hal_access_available = plan.hal.backend == BackendKind::Metal && plan.hal.available;
    let construction_description_available = plan.describe_native_construction().is_ok();
    let apple_iosurface_plan_available =
        super::metal::plan_apple_iosurface_descriptor(plan).is_ok();
    let apple_metal_texture_plan_available = super::metal::plan_apple_iosurface_descriptor(plan)
        .and_then(|descriptor| super::metal::plan_metal_texture_descriptor(&descriptor))
        .is_ok();
    let apple_wgpu_wrap_preflight_available = plan.ownership == ResourceOwnership::TextureTimeOwned
        && plan.lifecycle == ResourceLifecycle::Planned
        && plan.synchronization == plan_synchronization(InteropPath::MetalIoSurface)
        && !plan.synchronization.supports_cpu_fallback;
    let apple_gl_target_plan_available = describe_apple_gl_write_target_recipe_from_inspection(
        AppleWgpuTextureInspection::new(
            plan.texture.size.width,
            plan.texture.size.height,
            plan.descriptor.format,
            ResourceLifecycle::WrappedForWgpu,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
        ),
        PlatformKind::MacOS,
    )
    .is_ok();

    AppleResourceConstructionState {
        backend: plan.interop.backend,
        platform: plan.interop.platform,
        descriptor_valid,
        interop_plan_available,
        hal_access_available,
        gl_context_current,
        construction_description_available,
        apple_iosurface_plan_available,
        apple_metal_texture_plan_available,
        apple_wgpu_wrap_preflight_available,
        apple_gl_target_plan_available,
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn evaluate_private_macos_apple_resource_construction_readiness(
    plan: &crate::Wgpu29BuildPlan,
    gl_context_current: bool,
) -> ResourceConstructionReadinessReport {
    evaluate_apple_resource_construction_readiness_from_state(
        resource_construction_state_from_build_plan(plan, gl_context_current),
    )
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn construct_private_macos_apple_gl_wgpu_target<'gl>(
    adapter: &crate::Wgpu29Adapter<'_>,
    build_plan: &crate::Wgpu29BuildPlan,
    gl: &'gl texturetime_gleam::GleamGlContext<'gl>,
    config: ResourceConstructionConfig,
) -> Result<
    (
        AppleGlWriteTargetAllocation<'gl>,
        ResourceConstructionOutcome,
    ),
    TextureTimeError,
> {
    validate_resource_construction_config(config)?;

    if build_plan.interop.backend != BackendKind::Metal {
        return Err(TextureTimeError::ResourceConstructionUnavailable {
            backend: build_plan.interop.backend,
            platform: build_plan.interop.platform,
            reason: "private Apple construction requires Metal backend",
        });
    }

    if build_plan.interop.platform != PlatformKind::MacOS {
        return Err(TextureTimeError::ResourceConstructionUnavailable {
            backend: BackendKind::Metal,
            platform: build_plan.interop.platform,
            reason: "private Apple construction is implemented only for macOS",
        });
    }

    if build_plan.lifecycle != ResourceLifecycle::Planned {
        return Err(resource_construction_stage_error(
            ResourceConstructionStage::PlanSharedTexture,
            "private Apple construction requires Planned lifecycle",
        ));
    }

    if build_plan.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(resource_construction_stage_error(
            ResourceConstructionStage::PlanSharedTexture,
            "private Apple construction requires texturetime-owned resources",
        ));
    }

    let report = evaluate_private_macos_apple_resource_construction_readiness(build_plan, true);
    validate_apple_resource_construction_readiness_report(&report)?;

    let _native_construction = build_plan.describe_native_construction().map_err(|_| {
        resource_construction_stage_error(
            ResourceConstructionStage::PlanSharedTexture,
            "native construction description failed",
        )
    })?;
    let _metal_recipe = super::metal::describe_apple_metal_recipe(build_plan).map_err(|_| {
        resource_construction_stage_error(
            ResourceConstructionStage::PlanSharedTexture,
            "Apple Metal recipe planning failed",
        )
    })?;

    let iosurface = super::metal::allocate_iosurface_for_plan(build_plan).map_err(|_| {
        resource_construction_stage_error(
            ResourceConstructionStage::AllocateNativeStorage,
            "IOSurface allocation failed",
        )
    })?;
    let mut metal_texture = super::metal::create_metal_texture_for_iosurface(adapter, iosurface)
        .map_err(|_| {
            resource_construction_stage_error(
                ResourceConstructionStage::CreateNativeTextureView,
                "IOSurface-backed Metal texture creation failed",
            )
        })?;

    super::metal::initialize_apple_metal_texture_with_clear(
        adapter,
        &mut metal_texture,
        super::metal::AppleMetalInitializationConfig {
            strategy: config.initialization_strategy,
            clear_color: config.clear_color,
        },
    )
    .map_err(|_| {
        resource_construction_stage_error(
            ResourceConstructionStage::InitializeNativeContents,
            "Metal texture initialization failed",
        )
    })?;

    let wrap_report =
        super::metal::evaluate_apple_wgpu_wrap_readiness(adapter, &metal_texture, build_plan);
    if wrap_report.readiness != texturetime_core::WgpuWrapReadiness::Ready {
        return Err(resource_construction_stage_error(
            ResourceConstructionStage::WrapForWgpu,
            "wgpu wrapping readiness was not Ready",
        ));
    }

    let wgpu_backing = super::metal::wrap_initialized_apple_metal_texture_with_wgpu(
        adapter,
        metal_texture,
        build_plan,
    )
    .map_err(|_| {
        resource_construction_stage_error(
            ResourceConstructionStage::WrapForWgpu,
            "private wgpu texture wrapping failed",
        )
    })?;

    let _gl_recipe = describe_apple_gl_write_target_recipe(&wgpu_backing, PlatformKind::MacOS)
        .map_err(|_| {
            resource_construction_stage_error(
                ResourceConstructionStage::CreateGlWriteTarget,
                "Apple GL write target recipe planning failed",
            )
        })?;
    let gl_report = evaluate_apple_gl_write_target_readiness_with_gleam(
        &wgpu_backing,
        gl,
        PlatformKind::MacOS,
        None,
    );
    if gl_report.readiness != GlWriteTargetReadiness::Ready {
        return Err(resource_construction_stage_error(
            ResourceConstructionStage::CreateGlWriteTarget,
            "Apple GL write target readiness was not Ready",
        ));
    }

    let target =
        create_macos_cgl_write_target_with_gleam(wgpu_backing, gl, None).map_err(|_| {
            resource_construction_stage_error(
                ResourceConstructionStage::CreateGlWriteTarget,
                "private macOS CGL IOSurface GL target creation failed",
            )
        })?;

    Ok((target, successful_resource_construction_outcome()))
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

    fn test_wgpu_read_lease<'a>(
        target: &'a (),
        tracker: &'a AccessTracker,
    ) -> AppleWgpuReadLease<'a, (), ()> {
        AppleWgpuReadLease {
            target,
            view: (),
            permit: begin_wgpu_read_lease_access(tracker).unwrap(),
            outcome: successful_wgpu_read_lease_outcome(),
        }
    }

    fn test_sampled_binding_package<'a>(
        target: &'a (),
        tracker: &'a AccessTracker,
    ) -> AppleWgpuSampledBindingPackage<'a, (), (), (), (), ()> {
        AppleWgpuSampledBindingPackage {
            bind_group: (),
            sampler: (),
            bind_group_layout: (),
            lease: test_wgpu_read_lease(target, tracker),
            outcome: successful_sampled_binding_outcome(WgpuSamplerPlan::default()),
        }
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
    fn readiness_rejects_non_macos() {
        let report = evaluate_apple_gl_write_target_readiness_from_parts(
            inspection(),
            PlatformKind::Linux,
            true,
            None,
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::NotReady);
        assert!(!report.binding_path_planned);
        assert!(!report.supports_cpu_fallback);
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

    #[cfg(feature = "apple-gl-gleam")]
    #[test]
    fn cgl_pixel_format_mapping_is_explicit() {
        let rgba = plan_cgl_pixel_format(TextureTimeFormat::Rgba8Unorm).unwrap();
        let bgra = plan_cgl_pixel_format(TextureTimeFormat::Bgra8Unorm).unwrap();

        assert_eq!(rgba.internal_format, gleam::gl::RGBA);
        assert_eq!(rgba.format, gleam::gl::RGBA);
        assert_eq!(rgba.ty, gleam::gl::UNSIGNED_BYTE);
        assert_eq!(bgra.internal_format, gleam::gl::RGBA);
        assert_eq!(bgra.format, gleam::gl::BGRA);
        assert_eq!(bgra.ty, gleam::gl::UNSIGNED_INT_8_8_8_8_REV);
    }

    #[cfg(feature = "apple-gl-gleam")]
    #[test]
    fn fbo_completeness_failure_maps_to_backend_neutral_error() {
        let error =
            validate_framebuffer_status(gleam::gl::FRAMEBUFFER_INCOMPLETE_ATTACHMENT).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::GlFramebufferIncomplete {
                backend: BackendKind::Metal,
                status
            } if status == gleam::gl::FRAMEBUFFER_INCOMPLETE_ATTACHMENT
        ));
    }

    #[cfg(feature = "apple-gl-gleam")]
    #[test]
    fn gl_blit_filter_mapping_is_explicit() {
        assert_eq!(
            map_gl_blit_filter(GlBlitFilter::Nearest),
            gleam::gl::NEAREST
        );
        assert_eq!(map_gl_blit_filter(GlBlitFilter::Linear), gleam::gl::LINEAR);
    }

    #[test]
    fn created_gl_target_state_starts_clean() {
        let state = AppleGlWriteTargetState::ready_for_blit();

        assert_eq!(state.sync_state, CrossApiSyncState::Clean);
        validate_gl_blit_preconditions(state, GlRect::new(0, 0, 64, 32)).unwrap();
    }

    #[test]
    fn successful_gl_blit_state_marks_pending_wgpu_sync() {
        let mut state = AppleGlWriteTargetState::ready_for_blit();
        let outcome = apply_successful_gl_blit_state(&mut state);

        assert_eq!(state.sync_state, CrossApiSyncState::GlWritePendingWgpuSync);
        assert_eq!(
            outcome.sync_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert!(outcome.wrote_full_surface);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn empty_gl_blit_source_rect_is_rejected() {
        let state = AppleGlWriteTargetState::ready_for_blit();
        let error = validate_gl_blit_preconditions(state, GlRect::new(0, 0, 0, 32)).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidGlWrite {
                backend: BackendKind::Metal,
                ..
            }
        ));
    }

    #[test]
    fn target_cannot_blit_when_sync_is_pending() {
        let mut state = AppleGlWriteTargetState::ready_for_blit();
        state.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;

        let error = validate_gl_blit_preconditions(state, GlRect::new(0, 0, 64, 32)).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::SynchronizationRequired {
                backend: BackendKind::Metal,
                ..
            }
        ));
    }

    #[test]
    fn target_cannot_blit_when_lifecycle_is_not_wrapped_for_gl() {
        let mut state = AppleGlWriteTargetState::ready_for_blit();
        state.lifecycle = ResourceLifecycle::WrappedForWgpu;

        let error = validate_gl_blit_preconditions(state, GlRect::new(0, 0, 64, 32)).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidGlWrite {
                backend: BackendKind::Metal,
                ..
            }
        ));
    }

    #[test]
    fn target_cannot_blit_when_not_initialized() {
        let mut state = AppleGlWriteTargetState::ready_for_blit();
        state.initialization = ResourceInitialization::Uninitialized;

        let error = validate_gl_blit_preconditions(state, GlRect::new(0, 0, 64, 32)).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::UninitializedResource {
                backend: BackendKind::Metal,
                resource: "macOS CGL IOSurface target",
            }
        ));
    }

    #[test]
    fn access_tracker_conflict_rejects_gl_blit_access() {
        let tracker = AccessTracker::new();
        let _read = tracker.begin_wgpu_read().unwrap();

        let error = begin_gl_blit_access(&tracker).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::WgpuReading,
                requested: AccessState::GlWriting
            }
        ));
    }

    #[test]
    fn failure_path_does_not_change_sync_state() {
        let state = AppleGlWriteTargetState::ready_for_blit();
        let before = state.sync_state;

        let error = validate_gl_blit_preconditions(state, GlRect::new(1, 1, 1, 8)).unwrap_err();

        assert!(matches!(error, TextureTimeError::InvalidGlWrite { .. }));
        assert_eq!(state.sync_state, before);
    }

    #[test]
    fn gl_to_wgpu_sync_preconditions_require_pending_state() {
        let tracker = AccessTracker::new();
        let config = CrossApiSyncWaitConfig::default();

        let clean_error = validate_gl_to_wgpu_sync_preconditions(
            AppleGlWriteTargetState::ready_for_blit(),
            &tracker,
            config,
        )
        .unwrap_err();
        let mut unknown = AppleGlWriteTargetState::pending_wgpu_sync();
        unknown.sync_state = CrossApiSyncState::Unknown;
        let unknown_error =
            validate_gl_to_wgpu_sync_preconditions(unknown, &tracker, config).unwrap_err();

        assert!(matches!(
            clean_error,
            TextureTimeError::InvalidCrossApiSyncState {
                backend: BackendKind::Metal,
                current: CrossApiSyncState::Clean,
                expected: CrossApiSyncState::GlWritePendingWgpuSync,
            }
        ));
        assert!(matches!(
            unknown_error,
            TextureTimeError::InvalidCrossApiSyncState {
                backend: BackendKind::Metal,
                current: CrossApiSyncState::Unknown,
                expected: CrossApiSyncState::GlWritePendingWgpuSync,
            }
        ));
    }

    #[test]
    fn gl_to_wgpu_sync_preconditions_reject_zero_timeout() {
        let tracker = AccessTracker::new();
        let config = CrossApiSyncWaitConfig { timeout_ns: 0 };

        let error = validate_gl_to_wgpu_sync_preconditions(
            AppleGlWriteTargetState::pending_wgpu_sync(),
            &tracker,
            config,
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidSynchronizationConfig { .. }
        ));
    }

    #[test]
    fn gl_to_wgpu_sync_preconditions_reject_non_idle_access_tracker() {
        let tracker = AccessTracker::new();
        let _permit = tracker.begin_gl_write().unwrap();

        let error = validate_gl_to_wgpu_sync_preconditions(
            AppleGlWriteTargetState::pending_wgpu_sync(),
            &tracker,
            CrossApiSyncWaitConfig::default(),
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::GlWriting,
                requested: AccessState::Idle
            }
        ));
    }

    #[test]
    fn successful_gl_to_wgpu_sync_state_transitions_to_clean() {
        let mut state = AppleGlWriteTargetState::pending_wgpu_sync();
        let outcome = apply_successful_gl_to_wgpu_sync_state(&mut state);

        assert_eq!(state.sync_state, CrossApiSyncState::Clean);
        assert_eq!(
            outcome.previous_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert_eq!(outcome.next_state, CrossApiSyncState::Clean);
        assert_eq!(
            outcome.direction,
            CrossApiSynchronizationDirection::GlToWgpu
        );
        assert_eq!(
            outcome.strategy,
            texturetime_core::CrossApiSynchronizationStrategy::MacOsGlFenceClientWait
        );
        assert!(outcome.waited_on_gpu_completion);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn sync_timeout_and_wait_failure_leave_pending_state() {
        let config = CrossApiSyncWaitConfig { timeout_ns: 7 };
        let mut timeout_state = AppleGlWriteTargetState::pending_wgpu_sync();
        let timeout = apply_gl_client_wait_result_to_sync_state(
            &mut timeout_state,
            AppleGlClientWaitResult::TimeoutExpired,
            config,
        )
        .unwrap_err();
        let mut failed_state = AppleGlWriteTargetState::pending_wgpu_sync();
        let failed = apply_gl_client_wait_result_to_sync_state(
            &mut failed_state,
            AppleGlClientWaitResult::WaitFailed,
            config,
        )
        .unwrap_err();

        assert_eq!(
            timeout_state.sync_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert_eq!(
            failed_state.sync_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert!(matches!(
            timeout,
            TextureTimeError::CrossApiSynchronizationTimedOut {
                backend: BackendKind::Metal,
                direction: CrossApiSynchronizationDirection::GlToWgpu,
                timeout_ns: 7,
            }
        ));
        assert!(matches!(
            failed,
            TextureTimeError::CrossApiSynchronizationFailed {
                backend: BackendKind::Metal,
                direction: CrossApiSynchronizationDirection::GlToWgpu,
                ..
            }
        ));
    }

    #[test]
    fn wgpu_read_lease_readiness_is_not_ready_when_sync_pending() {
        let mut state = AppleWgpuReadLeaseState::ready();
        state.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;

        let report = evaluate_apple_wgpu_read_lease_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuReadLeaseReadiness::NotReady);
        assert_eq!(report.sync_state, CrossApiSyncState::GlWritePendingWgpuSync);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn wgpu_read_lease_readiness_is_ready_when_all_conditions_hold() {
        let report =
            evaluate_apple_wgpu_read_lease_readiness_from_state(AppleWgpuReadLeaseState::ready());

        assert_eq!(report.readiness, WgpuReadLeaseReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.lifecycle, ResourceLifecycle::WrappedForGl);
        assert_eq!(report.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(report.initialization, ResourceInitialization::Initialized);
        assert_eq!(report.access_state, AccessState::Idle);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert!(report.descriptor_matches);
        assert!(report.texture_usage_allows_binding);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn wgpu_read_lease_refuses_pending_gl_sync() {
        let mut state = AppleWgpuReadLeaseState::ready();
        state.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;

        let error = validate_apple_wgpu_read_lease_preconditions(state).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::WgpuReadLeaseUnavailable {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("pending GL write")
        ));
    }

    #[test]
    fn wgpu_read_lease_refuses_wrong_lifecycle() {
        let mut state = AppleWgpuReadLeaseState::ready();
        state.target_lifecycle = ResourceLifecycle::WrappedForWgpu;

        let error = validate_apple_wgpu_read_lease_preconditions(state).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidWgpuReadLeaseState {
                backend: BackendKind::Metal,
                lifecycle: ResourceLifecycle::WrappedForWgpu,
                initialization: ResourceInitialization::Initialized,
                sync_state: CrossApiSyncState::Clean,
            }
        ));
    }

    #[test]
    fn wgpu_read_lease_refuses_uninitialized_resource() {
        let mut state = AppleWgpuReadLeaseState::ready();
        state.initialization = ResourceInitialization::Uninitialized;

        let error = validate_apple_wgpu_read_lease_preconditions(state).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidWgpuReadLeaseState {
                backend: BackendKind::Metal,
                initialization: ResourceInitialization::Uninitialized,
                ..
            }
        ));
    }

    #[test]
    fn wgpu_read_lease_refuses_access_tracker_conflict() {
        let mut state = AppleWgpuReadLeaseState::ready();
        state.access_state = AccessState::GlWriting;

        let error = validate_apple_wgpu_read_lease_preconditions(state).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::GlWriting,
                requested: AccessState::WgpuReading
            }
        ));
    }

    #[test]
    fn wgpu_read_lease_outcome_is_wgpu_reading_clean_without_cpu_fallback() {
        let outcome = successful_wgpu_read_lease_outcome();

        assert_eq!(outcome.access_state_during_lease, AccessState::WgpuReading);
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn dropping_wgpu_read_lease_returns_access_tracker_to_idle() {
        let tracker = AccessTracker::new();
        let target = ();

        {
            let lease = test_wgpu_read_lease(&target, &tracker);
            assert_eq!(tracker.state(), AccessState::WgpuReading);
            assert_eq!(
                lease.outcome().access_state_during_lease,
                AccessState::WgpuReading
            );
            assert_eq!(lease.outcome().sync_state, CrossApiSyncState::Clean);
        }

        assert_eq!(tracker.state(), AccessState::Idle);
    }

    #[test]
    fn gl_write_cannot_begin_while_wgpu_read_lease_is_active() {
        let tracker = AccessTracker::new();
        let target = ();
        let _lease = test_wgpu_read_lease(&target, &tracker);

        let error = tracker.begin_gl_write().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::WgpuReading,
                requested: AccessState::GlWriting
            }
        ));
    }

    #[test]
    fn sampled_binding_readiness_is_not_ready_when_read_lease_is_not_ready() {
        let mut state = AppleWgpuSampledBindingState::ready();
        state.read_lease_ready = false;

        let report = evaluate_apple_wgpu_sampled_binding_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuSampledBindingReadiness::NotReady);
        assert!(!report.read_lease_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn sampled_binding_readiness_is_not_ready_when_sync_is_not_clean() {
        let mut state = AppleWgpuSampledBindingState::ready();
        state.read_lease.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;

        let report = evaluate_apple_wgpu_sampled_binding_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuSampledBindingReadiness::NotReady);
        assert_eq!(report.sync_state, CrossApiSyncState::GlWritePendingWgpuSync);
    }

    #[test]
    fn sampled_binding_readiness_is_ready_when_all_inputs_are_valid() {
        let report = evaluate_apple_wgpu_sampled_binding_readiness_from_state(
            AppleWgpuSampledBindingState::ready(),
        );

        assert_eq!(report.readiness, WgpuSampledBindingReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.lifecycle, ResourceLifecycle::WrappedForGl);
        assert_eq!(report.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(report.initialization, ResourceInitialization::Initialized);
        assert_eq!(report.access_state, AccessState::Idle);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert!(report.read_lease_ready);
        assert!(report.texture_usage_allows_binding);
        assert!(report.sampler_planned);
        assert!(report.bind_group_layout_planned);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn sampled_binding_outcome_is_wgpu_reading_clean_without_cpu_fallback() {
        let outcome = successful_sampled_binding_outcome(WgpuSamplerPlan::default());

        assert_eq!(
            outcome.access_state_during_binding,
            AccessState::WgpuReading
        );
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.sampler_filter, WgpuSamplerFilter::Nearest);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn sampled_binding_refuses_pending_gl_sync() {
        let mut state = AppleWgpuSampledBindingState::ready();
        state.read_lease.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;

        let error = validate_apple_wgpu_sampled_binding_preconditions(state).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::WgpuReadLeaseUnavailable {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("pending GL write")
        ));
    }

    #[test]
    fn sampled_binding_refuses_access_tracker_conflict() {
        let mut state = AppleWgpuSampledBindingState::ready();
        state.read_lease.access_state = AccessState::GlWriting;

        let error = validate_apple_wgpu_sampled_binding_preconditions(state).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::GlWriting,
                requested: AccessState::WgpuReading
            }
        ));
    }

    #[test]
    fn sampled_binding_package_lifetime_keeps_access_tracker_in_wgpu_reading() {
        let tracker = AccessTracker::new();
        let target = ();

        {
            let package = test_sampled_binding_package(&target, &tracker);
            assert_eq!(tracker.state(), AccessState::WgpuReading);
            assert_eq!(
                package.outcome().access_state_during_binding,
                AccessState::WgpuReading
            );
            assert_eq!(package.outcome().sync_state, CrossApiSyncState::Clean);
        }

        assert_eq!(tracker.state(), AccessState::Idle);
    }

    #[test]
    fn gl_write_cannot_begin_while_sampled_binding_package_is_alive() {
        let tracker = AccessTracker::new();
        let target = ();
        let _package = test_sampled_binding_package(&target, &tracker);

        let error = tracker.begin_gl_write().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::WgpuReading,
                requested: AccessState::GlWriting
            }
        ));
    }

    #[test]
    fn sampled_bind_group_layout_plan_uses_fixed_bindings() {
        let plan = Wgpu29SampledBindGroupLayoutPlan::default();

        assert_eq!(plan.texture_binding, 0);
        assert_eq!(plan.sampler_binding, 1);
    }

    #[test]
    fn sampled_sampler_filter_mapping_is_explicit() {
        assert_eq!(
            map_wgpu_sampler_filter(WgpuSamplerFilter::Nearest),
            wgpu::FilterMode::Nearest
        );
        assert_eq!(
            map_wgpu_sampler_filter(WgpuSamplerFilter::Linear),
            wgpu::FilterMode::Linear
        );
    }

    #[test]
    fn sampling_pipeline_readiness_is_not_ready_without_sampled_binding() {
        let mut state = AppleWgpuSamplingPipelineState::ready(TextureTimeFormat::Bgra8Unorm);
        state.sampled_binding_ready = false;

        let report = evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuRenderPipelineReadiness::NotReady);
        assert!(!report.sampled_binding_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn sampling_pipeline_readiness_is_ready_for_valid_plans() {
        let report = evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(
            AppleWgpuSamplingPipelineState::ready(TextureTimeFormat::Bgra8Unorm),
        );

        assert_eq!(report.readiness, WgpuRenderPipelineReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert!(report.sampled_binding_ready);
        assert!(report.shader_planned);
        assert!(report.pipeline_layout_planned);
        assert!(report.render_pipeline_planned);
        assert!(!report.supports_cpu_fallback);
        validate_apple_wgpu_sampling_pipeline_readiness_report(&report).unwrap();
    }

    #[test]
    fn sampling_pipeline_layout_plan_uses_group_zero() {
        let plan = Wgpu29SamplingPipelineLayoutPlan::default();

        assert_eq!(plan.sampled_bind_group_index, 0);
        validate_sampling_pipeline_layout_plan(&plan).unwrap();
    }

    #[test]
    fn sampling_render_pipeline_plan_accepts_bgra_and_rgba() {
        let bgra = Wgpu29SamplingRenderPipelinePlan::new(TextureTimeFormat::Bgra8Unorm);
        let rgba = Wgpu29SamplingRenderPipelinePlan::new(TextureTimeFormat::Rgba8Unorm);

        assert_eq!(bgra.color_target_format, TextureTimeFormat::Bgra8Unorm);
        assert_eq!(bgra.sampled_bind_group_index, 0);
        validate_sampling_render_pipeline_plan(&bgra).unwrap();
        assert_eq!(rgba.color_target_format, TextureTimeFormat::Rgba8Unorm);
        assert_eq!(rgba.sampled_bind_group_index, 0);
        validate_sampling_render_pipeline_plan(&rgba).unwrap();
    }

    #[test]
    fn sampling_pipeline_outcome_uses_group_zero_without_cpu_fallback() {
        let plan = Wgpu29SamplingRenderPipelinePlan::new(TextureTimeFormat::Bgra8Unorm);
        let outcome = successful_sampling_pipeline_outcome(&plan);

        assert_eq!(outcome.color_target_format, TextureTimeFormat::Bgra8Unorm);
        assert_eq!(outcome.sampled_binding_group_index, 0);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn sampling_shader_contract_matches_sampled_binding_package() {
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("@group(0) @binding(0)"));
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("texture_2d<f32>"));
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("@group(0) @binding(1)"));
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("var texturetime_sampler: sampler"));
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("@builtin(vertex_index)"));
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("textureSample"));
        assert!(PRIVATE_SAMPLING_SHADER_WGSL.contains("array<vec2<f32>, 3>"));
    }

    #[test]
    fn sampling_pipeline_readiness_rejects_unplanned_shader_layout_or_pipeline() {
        let mut state = AppleWgpuSamplingPipelineState::ready(TextureTimeFormat::Bgra8Unorm);
        state.shader_planned = false;
        assert_eq!(
            evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(state).readiness,
            WgpuRenderPipelineReadiness::NotReady
        );

        let mut state = AppleWgpuSamplingPipelineState::ready(TextureTimeFormat::Bgra8Unorm);
        state.pipeline_layout_planned = false;
        assert_eq!(
            evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(state).readiness,
            WgpuRenderPipelineReadiness::NotReady
        );

        let mut state = AppleWgpuSamplingPipelineState::ready(TextureTimeFormat::Bgra8Unorm);
        state.render_pipeline_planned = false;
        assert_eq!(
            evaluate_apple_wgpu_sampling_pipeline_readiness_from_state(state).readiness,
            WgpuRenderPipelineReadiness::NotReady
        );
    }

    #[test]
    fn render_pass_encoding_readiness_is_not_ready_without_sampled_binding() {
        let mut state = AppleWgpuRenderPassEncodingState::ready(TextureTimeFormat::Bgra8Unorm);
        state.sampled_binding_ready = false;

        let report = evaluate_apple_wgpu_render_pass_encoding_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuRenderPassEncodingReadiness::NotReady);
        assert!(!report.sampled_binding_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn render_pass_encoding_readiness_is_not_ready_without_pipeline() {
        let mut state = AppleWgpuRenderPassEncodingState::ready(TextureTimeFormat::Bgra8Unorm);
        state.render_pipeline_ready = false;

        let report = evaluate_apple_wgpu_render_pass_encoding_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuRenderPassEncodingReadiness::NotReady);
        assert!(!report.render_pipeline_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn render_pass_encoding_readiness_is_ready_for_valid_private_packages() {
        let report = evaluate_apple_wgpu_render_pass_encoding_readiness_from_state(
            AppleWgpuRenderPassEncodingState::ready(TextureTimeFormat::Bgra8Unorm),
        );

        assert_eq!(report.readiness, WgpuRenderPassEncodingReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert!(report.sampled_binding_ready);
        assert!(report.render_pipeline_ready);
        assert_eq!(report.access_state, AccessState::WgpuReading);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert!(report.output_load_op_planned);
        assert!(report.output_store_op_planned);
        assert!(!report.supports_cpu_fallback);
        validate_apple_wgpu_render_pass_encoding_readiness_report(&report).unwrap();
    }

    #[test]
    fn render_target_plan_defaults_to_load_and_store() {
        let plan = Wgpu29RenderTargetPlan::new(TextureTimeFormat::Bgra8Unorm);

        assert_eq!(plan.format, TextureTimeFormat::Bgra8Unorm);
        assert_eq!(plan.load_policy, WgpuRenderOutputLoadPolicy::Load);
        assert_eq!(plan.store_policy, WgpuRenderOutputStorePolicy::Store);
        assert!(render_output_policy_is_supported(&plan));
        validate_render_target_plan(&plan).unwrap();
    }

    #[test]
    fn render_output_policy_mapping_is_explicit() {
        assert!(matches!(
            map_render_output_load_policy(WgpuRenderOutputLoadPolicy::Load),
            Ok(wgpu::LoadOp::Load)
        ));
        assert!(matches!(
            map_render_output_load_policy(WgpuRenderOutputLoadPolicy::ClearTransparent),
            Err(TextureTimeError::UnsupportedRenderOutputPolicy { .. })
        ));
        assert!(matches!(
            map_render_output_store_policy(WgpuRenderOutputStorePolicy::Store),
            Ok(wgpu::StoreOp::Store)
        ));
    }

    #[test]
    fn render_pass_encoding_outcome_draws_fullscreen_triangle() {
        let outcome = successful_render_pass_encoding_outcome();

        assert!(outcome.drew_fullscreen_triangle);
        assert_eq!(
            outcome.sampled_binding_group_index,
            PRIVATE_SAMPLED_BIND_GROUP_INDEX
        );
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
        assert_eq!(
            outcome.access_state_during_encoding,
            AccessState::WgpuReading
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn render_pass_pipeline_format_must_match_render_target_format() {
        let binding = successful_sampled_binding_outcome(WgpuSamplerPlan::default());
        let pipeline =
            WgpuRenderPipelineOutcome::private_sampled_pipeline(TextureTimeFormat::Bgra8Unorm, 0);
        let target = Wgpu29RenderTargetPlan::new(TextureTimeFormat::Rgba8Unorm);

        let error = validate_render_pass_package_contract(binding, pipeline, &target).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::WgpuRenderPassEncodingUnavailable {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("color target format")
        ));
    }

    #[test]
    fn render_pass_bind_group_index_is_zero() {
        let binding = successful_sampled_binding_outcome(WgpuSamplerPlan::default());
        let pipeline =
            WgpuRenderPipelineOutcome::private_sampled_pipeline(TextureTimeFormat::Bgra8Unorm, 1);
        let target = Wgpu29RenderTargetPlan::new(TextureTimeFormat::Bgra8Unorm);

        let error = validate_render_pass_package_contract(binding, pipeline, &target).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::WgpuRenderPassEncodingUnavailable {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("bind group index 0")
        ));
    }

    #[test]
    fn render_pass_draw_ranges_are_fullscreen_triangle_only() {
        assert_eq!(PRIVATE_FULLSCREEN_TRIANGLE_VERTEX_START, 0);
        assert_eq!(PRIVATE_FULLSCREEN_TRIANGLE_VERTEX_END, 3);
        assert_eq!(PRIVATE_FULLSCREEN_TRIANGLE_INSTANCE_START, 0);
        assert_eq!(PRIVATE_FULLSCREEN_TRIANGLE_INSTANCE_END, 1);
    }

    #[test]
    fn render_pass_encoding_contract_does_not_mutate_sync_state() {
        let binding = successful_sampled_binding_outcome(WgpuSamplerPlan::default());
        let pipeline =
            WgpuRenderPipelineOutcome::private_sampled_pipeline(TextureTimeFormat::Bgra8Unorm, 0);
        let target = Wgpu29RenderTargetPlan::new(TextureTimeFormat::Bgra8Unorm);

        validate_render_pass_package_contract(binding, pipeline, &target).unwrap();
        let outcome = successful_render_pass_encoding_outcome();

        assert_eq!(binding.sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
    }

    #[test]
    fn command_submission_wait_config_rejects_zero_timeout() {
        let error =
            validate_wgpu_submission_wait_config(WgpuSubmissionWaitConfig { timeout_ns: 0 })
                .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidWgpuSubmissionConfig { reason }
                if reason.contains("greater than zero")
        ));
    }

    #[test]
    fn command_submission_readiness_is_not_ready_without_render_pass_encoding() {
        let mut state = AppleWgpuCommandSubmissionState::ready();
        state.render_pass_encoding_ready = false;

        let report = evaluate_apple_wgpu_command_submission_readiness_from_state(state);

        assert_eq!(report.readiness, WgpuCommandSubmissionReadiness::NotReady);
        assert!(!report.render_pass_encoding_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn command_submission_readiness_is_ready_for_valid_private_inputs() {
        let report = evaluate_apple_wgpu_command_submission_readiness_from_state(
            AppleWgpuCommandSubmissionState::ready(),
        );

        assert_eq!(report.readiness, WgpuCommandSubmissionReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert!(report.sampled_binding_ready);
        assert!(report.render_pipeline_ready);
        assert!(report.render_pass_encoding_ready);
        assert!(report.output_view_provided);
        assert!(report.queue_provided);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert_eq!(report.access_state, AccessState::WgpuReading);
        assert_eq!(report.strategy, WgpuSubmissionStrategy::BlockingDevicePoll);
        assert!(!report.supports_cpu_fallback);
        validate_apple_wgpu_command_submission_readiness_report(&report).unwrap();
    }

    #[test]
    fn command_submission_outcome_success_returns_clean_state() {
        let mut state = AppleGlWriteTargetState {
            lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::Clean,
        };
        let previous = state.sync_state;
        mark_wgpu_read_submission_pending(&mut state);
        assert_eq!(state.sync_state, CrossApiSyncState::WgpuReadPendingGlSync);

        let outcome = apply_wgpu_submission_completion_state(
            &mut state,
            previous,
            AppleWgpuSubmissionCompletion::Completed,
            WgpuSubmissionWaitConfig::default(),
        )
        .unwrap();

        assert_eq!(state.sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.strategy, WgpuSubmissionStrategy::BlockingDevicePoll);
        assert!(outcome.submitted);
        assert!(outcome.waited_for_completion);
        assert_eq!(outcome.previous_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.next_sync_state, CrossApiSyncState::Clean);
        assert_eq!(
            outcome.access_state_during_submission,
            AccessState::WgpuReading
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn command_submission_timeout_leaves_wgpu_read_pending_gl_sync() {
        let mut state = AppleGlWriteTargetState {
            lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::WgpuReadPendingGlSync,
        };

        let error = apply_wgpu_submission_completion_state(
            &mut state,
            CrossApiSyncState::Clean,
            AppleWgpuSubmissionCompletion::TimedOut,
            WgpuSubmissionWaitConfig { timeout_ns: 7 },
        )
        .unwrap_err();

        assert_eq!(state.sync_state, CrossApiSyncState::WgpuReadPendingGlSync);
        assert!(matches!(
            error,
            TextureTimeError::WgpuCommandSubmissionTimedOut {
                backend: BackendKind::Metal,
                timeout_ns: 7
            }
        ));
    }

    #[test]
    fn command_submission_wait_failure_leaves_wgpu_read_pending_gl_sync() {
        let mut state = AppleGlWriteTargetState {
            lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::WgpuReadPendingGlSync,
        };

        let error = apply_wgpu_submission_completion_state(
            &mut state,
            CrossApiSyncState::Clean,
            AppleWgpuSubmissionCompletion::Failed,
            WgpuSubmissionWaitConfig::default(),
        )
        .unwrap_err();

        assert_eq!(state.sync_state, CrossApiSyncState::WgpuReadPendingGlSync);
        assert!(matches!(
            error,
            TextureTimeError::WgpuCommandCompletionFailed {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("completion")
        ));
    }

    #[test]
    fn gl_write_is_rejected_while_wgpu_read_is_pending_gl_sync() {
        let state = AppleGlWriteTargetState {
            lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::WgpuReadPendingGlSync,
        };

        let error = validate_gl_blit_preconditions(
            state,
            GlRect {
                x0: 0,
                y0: 0,
                x1: 1,
                y1: 1,
            },
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::SynchronizationRequired {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("pending")
        ));
    }

    #[test]
    fn sampled_binding_package_lifetime_is_modeled_through_submission() {
        let tracker = AccessTracker::new();
        let target = ();
        let package = test_sampled_binding_package(&target, &tracker);
        assert_eq!(tracker.state(), AccessState::WgpuReading);

        let pipeline =
            WgpuRenderPipelineOutcome::private_sampled_pipeline(TextureTimeFormat::Bgra8Unorm, 0);
        let render_pass = successful_render_pass_encoding_outcome();
        validate_wgpu_command_submission_contract(
            CrossApiSyncState::Clean,
            package.outcome(),
            pipeline,
            render_pass,
        )
        .unwrap();

        drop(package);
        assert_eq!(tracker.state(), AccessState::Idle);
    }

    #[test]
    fn frame_pipeline_readiness_rejects_missing_output_view() {
        let mut state = AppleFramePipelineState::ready();
        state.output_view_provided = false;

        let report = evaluate_apple_frame_pipeline_readiness_from_state(state);

        assert_eq!(report.readiness, FramePipelineReadiness::NotReady);
        assert!(!report.output_view_provided);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_readiness_rejects_missing_queue() {
        let mut state = AppleFramePipelineState::ready();
        state.queue_provided = false;

        let report = evaluate_apple_frame_pipeline_readiness_from_state(state);

        assert_eq!(report.readiness, FramePipelineReadiness::NotReady);
        assert!(!report.queue_provided);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_readiness_rejects_missing_gl_context_evidence() {
        let mut state = AppleFramePipelineState::ready();
        state.gl_context_current = false;

        let report = evaluate_apple_frame_pipeline_readiness_from_state(state);

        assert_eq!(report.readiness, FramePipelineReadiness::NotReady);
        assert!(!report.gl_context_current);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_readiness_rejects_non_clean_start_state() {
        let mut state = AppleFramePipelineState::ready();
        state.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;

        let report = evaluate_apple_frame_pipeline_readiness_from_state(state);

        assert_eq!(report.readiness, FramePipelineReadiness::NotReady);
        assert_eq!(report.sync_state, CrossApiSyncState::GlWritePendingWgpuSync);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_readiness_is_ready_for_valid_private_stage_inputs() {
        let report =
            evaluate_apple_frame_pipeline_readiness_from_state(AppleFramePipelineState::ready());

        assert_eq!(report.readiness, FramePipelineReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.platform, PlatformKind::MacOS);
        assert_eq!(report.target_lifecycle, ResourceLifecycle::WrappedForGl);
        assert_eq!(report.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(report.initialization, ResourceInitialization::Initialized);
        assert_eq!(report.access_state, AccessState::Idle);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert!(report.output_view_provided);
        assert!(report.queue_provided);
        assert!(report.gl_context_current);
        assert!(report.can_blit_from_current_read_framebuffer);
        assert!(report.can_synchronize_gl_to_wgpu);
        assert!(report.can_create_sampled_binding_package);
        assert!(report.can_create_sampling_pipeline_package);
        assert!(report.can_submit_wgpu_commands);
        assert!(!report.supports_cpu_fallback);
        validate_apple_frame_pipeline_readiness_report(&report).unwrap();
    }

    #[test]
    fn surface_frame_readiness_rejects_missing_surface() {
        let mut state = AppleSurfaceFrameState::ready();
        state.surface_provided = false;

        let report = evaluate_apple_surface_frame_readiness_from_state(state);

        assert_eq!(SurfaceFrameReadiness::Ready, SurfaceFrameReadiness::Ready);
        assert_eq!(report.readiness, SurfaceFrameReadiness::NotReady);
        assert!(!report.surface_provided);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_readiness_rejects_missing_queue() {
        let mut state = AppleSurfaceFrameState::ready();
        state.queue_provided = false;

        let report = evaluate_apple_surface_frame_readiness_from_state(state);

        assert_eq!(report.readiness, SurfaceFrameReadiness::NotReady);
        assert!(!report.queue_provided);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_readiness_rejects_unready_frame_pipeline() {
        let mut state = AppleSurfaceFrameState::ready();
        state.frame_pipeline_ready = false;

        let report = evaluate_apple_surface_frame_readiness_from_state(state);

        assert_eq!(report.readiness, SurfaceFrameReadiness::NotReady);
        assert!(!report.frame_pipeline_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_readiness_is_ready_for_valid_private_inputs() {
        let report =
            evaluate_apple_surface_frame_readiness_from_state(AppleSurfaceFrameState::ready());

        assert_eq!(report.readiness, SurfaceFrameReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.platform, PlatformKind::MacOS);
        assert!(report.frame_pipeline_ready);
        assert!(report.surface_provided);
        assert!(report.queue_provided);
        assert_eq!(report.surface_format, TextureTimeFormat::Bgra8Unorm);
        assert!(report.output_view_created);
        assert!(report.present_planned);
        assert!(!report.supports_cpu_fallback);
        validate_apple_surface_frame_readiness_report(&report).unwrap();
    }

    #[test]
    fn resource_construction_readiness_rejects_invalid_descriptor() {
        let mut state = AppleResourceConstructionState::ready();
        state.descriptor_valid = false;

        let report = evaluate_apple_resource_construction_readiness_from_state(state);

        assert_eq!(report.readiness, ResourceConstructionReadiness::NotReady);
        assert!(!report.descriptor_valid);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_readiness_rejects_unavailable_hal_access() {
        let mut state = AppleResourceConstructionState::ready();
        state.hal_access_available = false;

        let report = evaluate_apple_resource_construction_readiness_from_state(state);

        assert_eq!(report.readiness, ResourceConstructionReadiness::NotReady);
        assert!(!report.hal_access_available);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_readiness_rejects_missing_gl_context_evidence() {
        let mut state = AppleResourceConstructionState::ready();
        state.gl_context_current = false;

        let report = evaluate_apple_resource_construction_readiness_from_state(state);

        assert_eq!(report.readiness, ResourceConstructionReadiness::NotReady);
        assert!(!report.gl_context_current);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_readiness_is_ready_for_valid_private_inputs() {
        let report = evaluate_apple_resource_construction_readiness_from_state(
            AppleResourceConstructionState::ready(),
        );

        assert_eq!(report.readiness, ResourceConstructionReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.platform, PlatformKind::MacOS);
        assert!(report.descriptor_valid);
        assert!(report.interop_plan_available);
        assert!(report.hal_access_available);
        assert!(report.gl_context_current);
        assert!(report.construction_description_available);
        assert!(report.apple_iosurface_plan_available);
        assert!(report.apple_metal_texture_plan_available);
        assert!(report.apple_wgpu_wrap_preflight_available);
        assert!(report.apple_gl_target_plan_available);
        assert!(!report.supports_cpu_fallback);
        validate_apple_resource_construction_readiness_report(&report).unwrap();
    }

    #[test]
    fn resource_construction_config_validation_uses_metal_clear() {
        validate_resource_construction_config(ResourceConstructionConfig::default()).unwrap();

        let error = validate_resource_construction_config(ResourceConstructionConfig::new(
            texturetime_core::InitializationStrategy::ExternalProducerFullWrite,
            texturetime_core::ClearColor::default(),
        ))
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidResourceConstructionConfig { reason }
                if reason.contains("MetalRenderPassClear")
        ));
    }

    #[test]
    fn surface_frame_config_validation_rejects_invalid_private_frame() {
        let frame =
            FramePipelineConfig::new(GlRect::new(0, 0, 0, 32), TextureTimeFormat::Bgra8Unorm);
        let error = validate_surface_frame_config(SurfaceFrameConfig::new(
            frame,
            TextureTimeFormat::Bgra8Unorm,
        ))
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidSurfaceFrameConfig { reason }
                if reason.contains("invalid private frame")
        ));
    }

    #[test]
    fn surface_frame_acquisition_failure_maps_to_backend_neutral_error() {
        let timeout =
            map_surface_frame_acquisition_failure(AppleSurfaceFrameAcquisitionFailure::Timeout);
        let occluded =
            map_surface_frame_acquisition_failure(AppleSurfaceFrameAcquisitionFailure::Occluded);
        let outdated =
            map_surface_frame_acquisition_failure(AppleSurfaceFrameAcquisitionFailure::Outdated);
        let lost = map_surface_frame_acquisition_failure(AppleSurfaceFrameAcquisitionFailure::Lost);
        let validation =
            map_surface_frame_acquisition_failure(AppleSurfaceFrameAcquisitionFailure::Validation);

        assert!(matches!(
            timeout,
            TextureTimeError::SurfaceFrameAcquisitionFailed {
                backend: BackendKind::Metal,
                reason: "timeout"
            }
        ));
        assert!(matches!(
            occluded,
            TextureTimeError::SurfaceFrameAcquisitionFailed {
                backend: BackendKind::Metal,
                reason: "occluded surface"
            }
        ));
        assert!(matches!(
            outdated,
            TextureTimeError::SurfaceFrameAcquisitionFailed {
                backend: BackendKind::Metal,
                reason: "outdated surface"
            }
        ));
        assert!(matches!(
            lost,
            TextureTimeError::SurfaceFrameAcquisitionFailed {
                backend: BackendKind::Metal,
                reason: "lost surface"
            }
        ));
        assert!(matches!(
            validation,
            TextureTimeError::SurfaceFrameAcquisitionFailed {
                backend: BackendKind::Metal,
                reason: "surface validation error"
            }
        ));
    }

    #[test]
    fn surface_frame_success_outcome_records_presented_clean_idle() {
        let gl_write = GlWriteOutcome::full_surface_pending_wgpu_sync();
        let sync = CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
            CrossApiSyncState::GlWritePendingWgpuSync,
        );
        let submission =
            WgpuCommandSubmissionOutcome::blocking_device_poll_success(CrossApiSyncState::Clean);
        let frame = FramePipelineOutcome::completed_macos_metal(gl_write, sync, submission);
        let outcome = successful_surface_frame_outcome(frame);

        assert!(outcome.acquired_surface_texture);
        assert!(outcome.encoded_and_submitted_frame);
        assert!(outcome.waited_for_completion);
        assert!(outcome.presented);
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_failure_after_acquisition_does_not_present() {
        let outcome = surface_frame_failure_after_acquisition_outcome(
            None,
            CrossApiSyncState::WgpuReadPendingGlSync,
            AccessState::Idle,
        );

        assert!(outcome.acquired_surface_texture);
        assert!(!outcome.encoded_and_submitted_frame);
        assert!(!outcome.waited_for_completion);
        assert!(!outcome.presented);
        assert_eq!(
            outcome.final_sync_state,
            CrossApiSyncState::WgpuReadPendingGlSync
        );
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_success_outcome_records_completed_clean_idle() {
        let outcome = successful_resource_construction_outcome();

        assert!(outcome.completed);
        assert_eq!(outcome.last_stage, ResourceConstructionStage::Completed);
        assert_eq!(outcome.final_lifecycle, ResourceLifecycle::WrappedForGl);
        assert_eq!(outcome.final_ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(
            outcome.final_initialization,
            ResourceInitialization::Initialized
        );
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_failure_semantics_record_failed_stage() {
        let allocation =
            resource_construction_failure_outcome(ResourceConstructionStage::AllocateNativeStorage);
        assert!(!allocation.completed);
        assert_eq!(
            allocation.last_stage,
            ResourceConstructionStage::AllocateNativeStorage
        );

        let metal_texture = resource_construction_failure_outcome(
            ResourceConstructionStage::CreateNativeTextureView,
        );
        assert_eq!(
            metal_texture.last_stage,
            ResourceConstructionStage::CreateNativeTextureView
        );

        let initialization = resource_construction_failure_outcome(
            ResourceConstructionStage::InitializeNativeContents,
        );
        assert_eq!(
            initialization.last_stage,
            ResourceConstructionStage::InitializeNativeContents
        );
        assert_eq!(
            initialization.final_initialization,
            ResourceInitialization::Uninitialized
        );

        let wrap = resource_construction_failure_outcome(ResourceConstructionStage::WrapForWgpu);
        assert_eq!(wrap.last_stage, ResourceConstructionStage::WrapForWgpu);
        assert_eq!(wrap.final_lifecycle, ResourceLifecycle::WrappedForMetal);

        let gl_target =
            resource_construction_failure_outcome(ResourceConstructionStage::CreateGlWriteTarget);
        assert_eq!(
            gl_target.last_stage,
            ResourceConstructionStage::CreateGlWriteTarget
        );
        assert_eq!(gl_target.final_lifecycle, ResourceLifecycle::WrappedForWgpu);
        assert_eq!(gl_target.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(gl_target.final_access_state, AccessState::Idle);
        assert!(!gl_target.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_stage_error_is_backend_neutral() {
        let error = resource_construction_stage_error(
            ResourceConstructionStage::CreateGlWriteTarget,
            "GL target creation failed",
        );

        assert!(matches!(
            error,
            TextureTimeError::ResourceConstructionFailed {
                backend: BackendKind::Metal,
                stage: ResourceConstructionStage::CreateGlWriteTarget,
                reason: "GL target creation failed",
            }
        ));
    }

    #[test]
    fn adr_documents_accepted_resource_chain_ownership_model() {
        let adr = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../docs/adr/0008-apple-resource-chain-ownership.md"),
        )
        .expect("Phase 25 ownership ADR must be readable");

        assert!(adr.contains("Accepted in Phase 25"));
        assert!(adr.contains("AppleGlWriteTargetAllocation"));
        assert!(adr.contains("owns AppleWgpuTextureAllocation"));
        assert!(adr.contains("GL target no longer borrows"));
        assert!(adr.contains("Read leases borrow the owning GL target"));
        assert!(adr.contains("No self-referential struct is required"));
        assert!(adr.contains("unsafe lifetime extension"));
        assert!(adr.contains("raw IOSurface, Metal, GL, and wgpu handles private"));
        assert!(adr.contains("public facade still exposes no IOSurface"));
    }

    #[test]
    fn frame_pipeline_success_outcome_records_completed_clean_idle() {
        let gl_write = GlWriteOutcome::full_surface_pending_wgpu_sync();
        let sync = CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
            CrossApiSyncState::GlWritePendingWgpuSync,
        );
        let submission =
            WgpuCommandSubmissionOutcome::blocking_device_poll_success(CrossApiSyncState::Clean);
        let outcome = FramePipelineOutcome::completed_macos_metal(gl_write, sync, submission);

        assert!(outcome.completed);
        assert_eq!(outcome.last_stage, FramePipelineStage::Completed);
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_gl_blit_failure_records_stage_and_clean_state() {
        let outcome = frame_pipeline_failure_outcome(
            FramePipelineStage::GlProducerBlit,
            None,
            None,
            None,
            CrossApiSyncState::Clean,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(outcome.last_stage, FramePipelineStage::GlProducerBlit);
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_gl_sync_timeout_records_stage_and_pending_state() {
        let outcome = frame_pipeline_failure_outcome(
            FramePipelineStage::GlToWgpuSynchronization,
            Some(GlWriteOutcome::full_surface_pending_wgpu_sync()),
            None,
            None,
            CrossApiSyncState::GlWritePendingWgpuSync,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(
            outcome.last_stage,
            FramePipelineStage::GlToWgpuSynchronization
        );
        assert_eq!(
            outcome.final_sync_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_sampled_binding_failure_leaves_clean_state() {
        let outcome = frame_pipeline_failure_outcome(
            FramePipelineStage::SampledBindingPackage,
            Some(GlWriteOutcome::full_surface_pending_wgpu_sync()),
            Some(CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
                CrossApiSyncState::GlWritePendingWgpuSync,
            )),
            None,
            CrossApiSyncState::Clean,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(
            outcome.last_stage,
            FramePipelineStage::SampledBindingPackage
        );
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
    }

    #[test]
    fn frame_pipeline_pipeline_package_failure_leaves_clean_state() {
        let outcome = frame_pipeline_failure_outcome(
            FramePipelineStage::SamplingPipelinePackage,
            Some(GlWriteOutcome::full_surface_pending_wgpu_sync()),
            Some(CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
                CrossApiSyncState::GlWritePendingWgpuSync,
            )),
            None,
            CrossApiSyncState::Clean,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(
            outcome.last_stage,
            FramePipelineStage::SamplingPipelinePackage
        );
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
    }

    #[test]
    fn frame_pipeline_wgpu_submission_timeout_records_stage_and_pending_state() {
        let outcome = frame_pipeline_failure_outcome(
            FramePipelineStage::WgpuSubmission,
            Some(GlWriteOutcome::full_surface_pending_wgpu_sync()),
            Some(CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
                CrossApiSyncState::GlWritePendingWgpuSync,
            )),
            None,
            CrossApiSyncState::WgpuReadPendingGlSync,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(outcome.last_stage, FramePipelineStage::WgpuSubmission);
        assert_eq!(
            outcome.final_sync_state,
            CrossApiSyncState::WgpuReadPendingGlSync
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_pending_wgpu_read_blocks_subsequent_gl_write() {
        let state = AppleGlWriteTargetState {
            lifecycle: ResourceLifecycle::WrappedForGl,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::WgpuReadPendingGlSync,
        };

        let error = validate_gl_blit_preconditions(state, GlRect::new(0, 0, 1, 1)).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::SynchronizationRequired {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("pending")
        ));
    }

    #[cfg(feature = "apple-gl-gleam")]
    #[test]
    fn gl_client_wait_result_mapping_is_explicit() {
        assert_eq!(
            map_gl_client_wait_result(GL_ALREADY_SIGNALED),
            AppleGlClientWaitResult::AlreadySignaled
        );
        assert_eq!(
            map_gl_client_wait_result(GL_CONDITION_SATISFIED),
            AppleGlClientWaitResult::ConditionSatisfied
        );
        assert_eq!(
            map_gl_client_wait_result(GL_TIMEOUT_EXPIRED),
            AppleGlClientWaitResult::TimeoutExpired
        );
        assert_eq!(
            map_gl_client_wait_result(GL_WAIT_FAILED),
            AppleGlClientWaitResult::WaitFailed
        );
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

        assert!(manifest.contains("apple-gl-gleam = [\"dep:gleam\", \"dep:texturetime-gleam\"]"));
        assert!(manifest.contains("experimental-macos-apple = [\"apple-gl-gleam\"]"));
        assert!(manifest.contains("gleam = { version = \"0.15\", optional = true }"));
        assert!(manifest.contains("texturetime-gleam"));
        assert!(manifest.contains("optional = true"));
        assert!(manifest.contains("default = []"));
    }

    #[test]
    fn source_guardrail_rejects_forbidden_gl_operations_outside_private_target_creation() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let bind_group_layout_token = [".create_bind", "_group_layout("].concat();
        let sampler_token = [".create", "_sampler("].concat();
        let bind_group_token = [".create_bind", "_group("].concat();
        let render_pipeline_token = ["create_render", "_pipeline"].concat();
        let pipeline_layout_token = ["create_pipeline", "_layout"].concat();
        let shader_module_token = ["create_shader", "_module"].concat();
        let command_encoder_token = ["create_command", "_encoder"].concat();
        let command_encoder_finish_token = [".", "finish("].concat();
        let device_poll_token = [".", "poll("].concat();
        let render_pass_begin_token = ["begin_render", "_pass"].concat();
        let set_pipeline_token = [".set", "_pipeline("].concat();
        let set_bind_group_token = [".set_bind", "_group("].concat();
        let draw_token = [".", "draw("].concat();
        let indexed_draw_token = [".", "draw", "_indexed("].concat();
        let queue_submit_token = ["Queue::", "submit"].concat();
        let method_submit_token = [".", "submit("].concat();
        let surface_acquire_token = ["get_current", "_texture"].concat();
        let present_token = [".", "present("].concat();
        let surface_configure_token = [".", "configure("].concat();
        let surf_make_token = ["create", "_surface"].concat();
        let window_handle_token = ["raw", "_window"].concat();
        let windowing_crate_token = ["t", "ao"].concat();
        let copy_to_buffer_token = ["copy_texture", "_to_buffer"].concat();
        let copy_to_texture_token = ["copy_texture", "_to_texture"].concat();
        let buffer_to_texture_copy_token = ["copy_buffer", "_to_texture"].concat();
        let write_tex_path_token = ["write", "_texture"].concat();
        let write_buf_path_token = ["write", "_buffer"].concat();
        let bundle_path_token = ["render", "_bundle"].concat();
        let indirect_draw_token = ["draw", "_indirect"].concat();
        let async_map_token = ["map", "_async"].concat();
        let forced_cleaning_token = ["force", "_clean"].concat();
        let reset_sync_token = ["reset", "_sync_state"].concat();
        let pending_discard_token = ["discard", "_pending"].concat();
        let recover_timeout_token = ["recover", "_after_timeout"].concat();
        let non_gl_target_sources = [
            "src/lib.rs",
            "src/backend/mod.rs",
            "src/backend/metal.rs",
            "src/backend/vulkan.rs",
            "src/backend/dx12.rs",
            "../texturetime-gleam/src/lib.rs",
        ];
        let forbidden = [
            ["glBlit", "Framebuffer"].concat(),
            ["glFence", "Sync"].concat(),
            ["glClient", "WaitSync"].concat(),
            ["glDelete", "Sync"].concat(),
            ["glRead", "Pixels"].concat(),
            [".blit", "_framebuffer"].concat(),
            [".fence", "_sync"].concat(),
            [".client", "_wait_sync"].concat(),
            [".delete", "_sync"].concat(),
            [".flush", "("].concat(),
            ["gl", "Finish"].concat(),
            ["gl", "Flush"].concat(),
            ["from_gl", "_texture"].concat(),
            ["import_gl", "_texture"].concat(),
            ["pub struct ", "GlTextureId"].concat(),
            bind_group_layout_token.clone(),
            sampler_token.clone(),
            bind_group_token.clone(),
            render_pipeline_token.clone(),
            pipeline_layout_token.clone(),
            shader_module_token.clone(),
            command_encoder_token.clone(),
            command_encoder_finish_token.clone(),
            device_poll_token.clone(),
            render_pass_begin_token.clone(),
            set_pipeline_token.clone(),
            set_bind_group_token.clone(),
            draw_token.clone(),
            indexed_draw_token.clone(),
            queue_submit_token.clone(),
            method_submit_token.clone(),
            surface_acquire_token.clone(),
            present_token.clone(),
            surface_configure_token.clone(),
            surf_make_token.clone(),
            window_handle_token.clone(),
            windowing_crate_token.clone(),
            copy_to_buffer_token.clone(),
            copy_to_texture_token.clone(),
            buffer_to_texture_copy_token.clone(),
            write_tex_path_token.clone(),
            write_buf_path_token.clone(),
            bundle_path_token.clone(),
            indirect_draw_token.clone(),
            async_map_token.clone(),
            forced_cleaning_token.clone(),
            reset_sync_token.clone(),
            pending_discard_token.clone(),
            recover_timeout_token.clone(),
        ];

        for relative in non_gl_target_sources {
            let source = std::fs::read_to_string(manifest_dir.join(relative)).unwrap();
            for forbidden in &forbidden {
                assert!(
                    !source.contains(forbidden),
                    "{relative} contains forbidden GL operation {forbidden}"
                );
            }
        }

        let apple_gl = std::fs::read_to_string(manifest_dir.join("src/backend/apple_gl.rs"))
            .expect("Apple GL backend source must be readable");
        assert!(apple_gl.contains("CGLTexImageIOSurface2D"));
        assert!(apple_gl.contains("CGLGetCurrentContext"));
        assert!(apple_gl.contains(&["glBlit", "Framebuffer"].concat()));
        assert!(apple_gl.contains(&["glFence", "Sync"].concat()));
        assert!(apple_gl.contains(&["glClient", "WaitSync"].concat()));
        assert!(apple_gl.contains(&["glDelete", "Sync"].concat()));
        assert!(!apple_gl.contains(&["glRead", "Pixels"].concat()));
        assert!(apple_gl.contains(&[".blit", "_framebuffer"].concat()));
        assert!(apple_gl.contains(&[".fence", "_sync"].concat()));
        assert!(apple_gl.contains(&[".client", "_wait_sync"].concat()));
        assert!(apple_gl.contains(&[".delete", "_sync"].concat()));
        assert!(!apple_gl.contains(&[".flush", "("].concat()));
        assert!(!apple_gl.contains(&["gl", "Finish"].concat()));
        assert!(!apple_gl.contains(&["gl", "Flush"].concat()));

        assert_eq!(apple_gl.matches(&bind_group_layout_token).count(), 1);
        assert_eq!(apple_gl.matches(&sampler_token).count(), 1);
        assert_eq!(apple_gl.matches(&bind_group_token).count(), 1);
        assert_eq!(apple_gl.matches(&render_pipeline_token).count(), 1);
        assert_eq!(apple_gl.matches(&pipeline_layout_token).count(), 1);
        assert_eq!(apple_gl.matches(&shader_module_token).count(), 1);
        assert_eq!(apple_gl.matches(&command_encoder_token).count(), 1);
        assert_eq!(apple_gl.matches(&command_encoder_finish_token).count(), 1);
        assert_eq!(apple_gl.matches(&method_submit_token).count(), 1);
        assert_eq!(apple_gl.matches(&device_poll_token).count(), 1);
        assert_eq!(apple_gl.matches(&render_pass_begin_token).count(), 1);
        assert_eq!(apple_gl.matches(&set_pipeline_token).count(), 1);
        assert_eq!(apple_gl.matches(&set_bind_group_token).count(), 1);
        assert_eq!(apple_gl.matches(&draw_token).count(), 1);
        assert_eq!(apple_gl.matches(&surface_acquire_token).count(), 1);
        assert_eq!(apple_gl.matches(&present_token).count(), 1);
        for forbidden in [
            indexed_draw_token,
            queue_submit_token,
            surface_configure_token,
            surf_make_token,
            window_handle_token,
            windowing_crate_token,
            copy_to_buffer_token,
            copy_to_texture_token,
            buffer_to_texture_copy_token,
            write_tex_path_token,
            write_buf_path_token,
            bundle_path_token,
            indirect_draw_token,
            async_map_token,
            forced_cleaning_token,
            reset_sync_token,
            pending_discard_token,
            recover_timeout_token,
        ] {
            assert!(!apple_gl.contains(&forbidden));
        }

        let orchestration_start = apple_gl
            .find("pub(crate) fn run_private_macos_apple_frame_pipeline")
            .expect("Phase 22 private frame orchestration function must exist");
        let orchestration_end = apple_gl[orchestration_start..]
            .find("\n}\n\n#[cfg(all(target_os = \"macos\", feature = \"apple-gl-gleam\"))]\npub(crate) fn evaluate_private_macos_apple_surface_frame_readiness")
            .map(|offset| orchestration_start + offset)
            .expect("Phase 22 private frame orchestration function end marker must exist");
        let orchestration = &apple_gl[orchestration_start..orchestration_end];

        for helper in [
            "blit_current_read_framebuffer_to_macos_cgl_target",
            "synchronize_macos_gl_write_for_wgpu_read",
            "create_private_sampled_binding_package_for_macos_target",
            "create_private_sampling_pipeline_package_for_macos_target",
            "submit_private_sampled_render_pass_for_macos_target",
        ] {
            assert!(
                orchestration.contains(helper),
                "orchestration must call existing helper {helper}"
            );
        }

        for forbidden in [
            "CGLTexImageIOSurface2D".to_owned(),
            ["glBlit", "Framebuffer"].concat(),
            ["glFence", "Sync"].concat(),
            ["glClient", "WaitSync"].concat(),
            ["glDelete", "Sync"].concat(),
            [".blit", "_framebuffer"].concat(),
            [".fence", "_sync"].concat(),
            [".client", "_wait_sync"].concat(),
            [".delete", "_sync"].concat(),
            bind_group_layout_token.clone(),
            sampler_token.clone(),
            bind_group_token.clone(),
            render_pipeline_token.clone(),
            pipeline_layout_token.clone(),
            shader_module_token.clone(),
            command_encoder_token.clone(),
            command_encoder_finish_token.clone(),
            method_submit_token.clone(),
            device_poll_token.clone(),
            render_pass_begin_token.clone(),
            set_pipeline_token.clone(),
            set_bind_group_token.clone(),
            draw_token.clone(),
        ] {
            assert!(
                !orchestration.contains(&forbidden),
                "orchestration directly contains forbidden low-level operation {forbidden}"
            );
        }

        let surface_start = apple_gl
            .find("pub(crate) fn run_private_macos_apple_surface_frame")
            .expect("Phase 23 private surface frame helper must exist");
        let surface_end = apple_gl[surface_start..]
            .find(
                "\n}\n\n#[cfg(all(target_os = \"macos\", feature = \"apple-gl-gleam\"))]\nfn resource_construction_state_from_build_plan",
            )
            .map(|offset| surface_start + offset)
            .expect("Phase 23 private surface frame helper end marker must exist");
        let surface_helper = &apple_gl[surface_start..surface_end];
        assert!(surface_helper.contains(&surface_acquire_token));
        assert!(surface_helper.contains("run_private_macos_apple_frame_pipeline"));
        assert!(surface_helper.contains(&present_token));
        for forbidden in [
            ["create_command", "_encoder"].concat(),
            [".", "submit("].concat(),
            [".", "poll("].concat(),
            ["begin_render", "_pass"].concat(),
            [".", "draw("].concat(),
            "CGLTexImageIOSurface2D".to_owned(),
            ["glBlit", "Framebuffer"].concat(),
            ["glFence", "Sync"].concat(),
            ["glClient", "WaitSync"].concat(),
            ["glDelete", "Sync"].concat(),
        ] {
            assert!(
                !surface_helper.contains(&forbidden),
                "surface helper directly contains forbidden low-level operation {forbidden}"
            );
        }

        let construction_start = apple_gl
            .find("pub(crate) fn construct_private_macos_apple_gl_wgpu_target")
            .expect("Phase 24 private construction boundary must exist");
        let construction_end = apple_gl[construction_start..]
            .find("\n}\n\n#[cfg(test)]")
            .map(|offset| construction_start + offset)
            .expect("Phase 24 private construction boundary end marker must exist");
        let construction = &apple_gl[construction_start..construction_end];
        assert!(construction.contains("AppleGlWriteTargetAllocation<'gl>"));
        assert!(construction.contains("ResourceConstructionOutcome"));
        assert!(construction.contains("allocate_iosurface_for_plan"));
        assert!(construction.contains("create_metal_texture_for_iosurface"));
        assert!(construction.contains("initialize_apple_metal_texture_with_clear"));
        assert!(construction.contains("wrap_initialized_apple_metal_texture_with_wgpu"));
        assert!(construction.contains("create_macos_cgl_write_target_with_gleam"));
        assert!(!construction.contains("ADR-deferred"));
        for forbidden in [
            "IOSurfaceRef::new".to_owned(),
            "newTextureWithDescriptor_iosurface_plane".to_owned(),
            ["create_texture", "_from_hal"].concat(),
            "CGLTexImageIOSurface2D".to_owned(),
            [".gen", "_textures("].concat(),
            [".gen", "_framebuffers("].concat(),
            [".framebuffer", "_texture"].concat(),
            [".blit", "_framebuffer"].concat(),
            [".fence", "_sync"].concat(),
            [".client", "_wait_sync"].concat(),
            [".delete", "_sync"].concat(),
            bind_group_layout_token,
            sampler_token,
            bind_group_token,
            render_pipeline_token,
            pipeline_layout_token,
            shader_module_token,
            command_encoder_token,
            command_encoder_finish_token,
            method_submit_token,
            device_poll_token,
            render_pass_begin_token,
            set_pipeline_token,
            set_bind_group_token,
            draw_token,
            surface_acquire_token,
            present_token,
        ] {
            assert!(
                !construction.contains(&forbidden),
                "construction boundary directly contains forbidden operation {forbidden}"
            );
        }

        for forbidden in [
            ["std::mem::", "transmute"].concat(),
            ["Box::", "leak"].concat(),
            ["static ", "mut"].concat(),
            ["OnceCell<&", "'static"].concat(),
            ["raw", " pointer owner/borrower"].concat(),
        ] {
            assert!(!apple_gl.contains(&forbidden));
        }

        let gl_target_definition = apple_gl
            .split("pub(crate) struct AppleGlWriteTargetAllocation<'gl>")
            .nth(1)
            .and_then(|tail| tail.split("\n}\n").next())
            .expect("Apple GL target allocation definition must exist");
        assert!(gl_target_definition.contains("backing: super::metal::AppleWgpuTextureAllocation"));
        assert!(!gl_target_definition.contains("&'gl super::metal::AppleWgpuTextureAllocation"));
        assert!(!gl_target_definition.contains("&'a super::metal::AppleWgpuTextureAllocation"));
        assert!(!gl_target_definition.contains("&super::metal::AppleWgpuTextureAllocation"));
        assert!(apple_gl
            .contains("Result<AppleWgpuReadLease<'lease, AppleGlWriteTargetAllocation<'gl>>"));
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
            let forbidden = [
                "GLuint".to_owned(),
                "GlTextureId".to_owned(),
                "GlFramebufferId".to_owned(),
                "AppleGlTextureName".to_owned(),
                "AppleGlFramebufferName".to_owned(),
                "pub struct GlWriteTarget".to_owned(),
                ["pub use ", "AppleGlWriteTargetAllocation"].concat(),
                ["pub fn ", "AppleGlWriteTargetAllocation"].concat(),
                ["pub target:", " AppleGlWriteTargetAllocation"].concat(),
                "gl_texture_id".to_owned(),
                "framebuffer_id".to_owned(),
                "IOSurfaceRef".to_owned(),
                "IOSurfaceID".to_owned(),
                "MTLTexture".to_owned(),
                "MTLDevice".to_owned(),
                "CGLContextObj".to_owned(),
                "CFTypeRef".to_owned(),
                "GLsync".to_owned(),
                ["wgpu", "::TextureView"].concat(),
                ["wgpu", "::BindGroup"].concat(),
                ["wgpu", "::Sampler"].concat(),
                ["wgpu", "::RenderPipeline"].concat(),
                ["wgpu", "::CommandEncoder"].concat(),
                ["wgpu", "::CommandBuffer"].concat(),
                ["wgpu", "::SurfaceTexture"].concat(),
                ["wgpu", "::SubmissionIndex"].concat(),
                ["wgpu", "::RenderPass"].concat(),
                ["wgpu", "::PipelineLayout"].concat(),
                ["wgpu", "::ShaderModule"].concat(),
                ["pub fn ", "bind_group"].concat(),
                ["pub fn ", "render_pipeline"].concat(),
                ["pub fn ", "command_encoder"].concat(),
                ["pub fn ", "command_buffer"].concat(),
                ["pub fn ", "queue"].concat(),
                ["pub fn ", "surface"].concat(),
                ["pub fn ", "submission"].concat(),
                ["pub fn ", "render_pass"].concat(),
                ["pub fn ", "pipeline_layout"].concat(),
                ["pub fn ", "shader_module"].concat(),
                ["pub fn ", "texture_view"].concat(),
                ["pub fn ", "texture", "(&self)"].concat(),
                "raw_iosurface".to_owned(),
                "raw_mtl_texture".to_owned(),
                ["pub fn ", "wgpu", "_texture"].concat(),
            ];

            for forbidden in forbidden {
                assert!(!source.contains(&forbidden));
            }
        }
    }
}
