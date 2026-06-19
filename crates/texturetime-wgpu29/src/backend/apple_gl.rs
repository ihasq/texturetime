//! Private Apple GL write target planning boundary.

#![allow(dead_code)]

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
use core::fmt;

use texturetime_core::{
    plan_synchronization, AccessState, AccessTracker, BackendKind, CrossApiSyncState, GlBlitFilter,
    GlRect, GlWriteOutcome, GlWriteTargetReadiness, GlWriteTargetReadinessReport, InteropPath,
    PlatformKind, ResourceInitialization, ResourceLifecycle, ResourceOwnership, TextureTimeError,
    TextureTimeFormat,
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
pub(crate) struct AppleGlWriteTargetAllocation<'a, 'gl> {
    wgpu: &'a super::metal::AppleWgpuTextureAllocation,
    gl: &'gl texturetime_gleam::GleamGlContext<'gl>,
    texture: AppleGlTextureName,
    framebuffer: AppleGlFramebufferName,
    width: u32,
    height: u32,
    format: TextureTimeFormat,
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
    sync_state: CrossApiSyncState,
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl fmt::Debug for AppleGlWriteTargetAllocation<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleGlWriteTargetAllocation")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("texture_target", &AppleGlTextureTarget::TextureRectangle)
            .field("lifecycle", &self.lifecycle)
            .field("ownership", &self.ownership)
            .field("initialization", &self.initialization)
            .field("sync_state", &self.sync_state)
            .finish_non_exhaustive()
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl AppleGlWriteTargetAllocation<'_, '_> {
    fn blit_state(&self) -> AppleGlWriteTargetState {
        AppleGlWriteTargetState {
            lifecycle: self.lifecycle,
            ownership: self.ownership,
            initialization: self.initialization,
            sync_state: self.sync_state,
        }
    }

    fn record_successful_blit(&mut self) -> GlWriteOutcome {
        self.sync_state = CrossApiSyncState::GlWritePendingWgpuSync;
        GlWriteOutcome::full_surface_pending_wgpu_sync()
    }
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
impl Drop for AppleGlWriteTargetAllocation<'_, '_> {
    fn drop(&mut self) {
        // The target lifetime is tied to GleamGlContext, whose
        // CurrentGlContextToken asserts currentness for this lifetime. GL
        // object deletion remains backend-private and does not expose object
        // names publicly.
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
pub(crate) fn create_macos_cgl_write_target_with_gleam<'a, 'gl>(
    allocation: &'a super::metal::AppleWgpuTextureAllocation,
    gl_context: &'gl texturetime_gleam::GleamGlContext<'gl>,
    tracker: Option<&AccessTracker>,
) -> Result<AppleGlWriteTargetAllocation<'a, 'gl>, TextureTimeError> {
    let report = evaluate_apple_gl_write_target_readiness_with_gleam(
        allocation,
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

    let recipe = describe_apple_gl_write_target_recipe(allocation, PlatformKind::MacOS)?;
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
        allocation.iosurface_for_cgl_binding(),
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
        wgpu: allocation,
        gl: gl_context,
        texture,
        framebuffer,
        width: recipe.width,
        height: recipe.height,
        format: recipe.format,
        lifecycle: ResourceLifecycle::WrappedForGl,
        ownership: ResourceOwnership::TextureTimeOwned,
        initialization: ResourceInitialization::Initialized,
        sync_state: CrossApiSyncState::Clean,
    })
}

#[cfg(all(target_os = "macos", feature = "apple-gl-gleam"))]
pub(crate) fn blit_current_read_framebuffer_to_macos_cgl_target(
    target: &mut AppleGlWriteTargetAllocation<'_, '_>,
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
        assert!(manifest.contains("gleam = { version = \"0.15\", optional = true }"));
        assert!(manifest.contains("texturetime-gleam"));
        assert!(manifest.contains("optional = true"));
        assert!(manifest.contains("default = []"));
    }

    #[test]
    fn source_guardrail_rejects_forbidden_gl_operations_outside_private_target_creation() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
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
            ["glRead", "Pixels"].concat(),
            [".blit", "_framebuffer"].concat(),
            [".flush", "("].concat(),
            ["from_gl", "_texture"].concat(),
            ["import_gl", "_texture"].concat(),
            ["pub struct ", "GlTextureId"].concat(),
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
        assert!(!apple_gl.contains(&["glRead", "Pixels"].concat()));
        assert!(apple_gl.contains(&[".blit", "_framebuffer"].concat()));
        assert!(!apple_gl.contains(&[".flush", "("].concat()));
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
                "AppleGlWriteTargetAllocation".to_owned(),
                "pub struct GlWriteTarget".to_owned(),
                "gl_texture_id".to_owned(),
                "framebuffer_id".to_owned(),
                "IOSurfaceRef".to_owned(),
                "IOSurfaceID".to_owned(),
                "MTLTexture".to_owned(),
                "MTLDevice".to_owned(),
                "CGLContextObj".to_owned(),
                "CFTypeRef".to_owned(),
                "raw_iosurface".to_owned(),
                "raw_mtl_texture".to_owned(),
                ["pub fn ", "wgpu_texture"].concat(),
            ];

            for forbidden in forbidden {
                assert!(!source.contains(&forbidden));
            }
        }
    }
}
