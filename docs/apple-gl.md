# Apple GL Write Target

Apple GL write target plan:

- Phase 15 implements a private macOS GL producer blit from the current `GL_READ_FRAMEBUFFER`.
- It creates a GL texture and framebuffer internally on macOS only.
- It can blit color from the currently-bound read framebuffer into the private target.
- It does not implement per-frame GPU synchronization.
- It does not expose GL object ids publicly.
- macOS planned path is CGLTexImageIOSurface2D.
- iOS OpenGL ES IOSurface binding is deferred.
- GL context currentness is represented by texturetime-gleam's CurrentGlContextToken.
- The GL write target will write into the same IOSurface-backed storage already wrapped privately for wgpu.
- CPU fallback is not allowed.

The Apple GL recipe lives in texturetime-wgpu29 because the IOSurface-backed
resource owners are private to that crate.
The dependency on texturetime-gleam is optional and only used to prove that a
Servo-compatible current GL context token exists.
The same apple-gl-gleam feature enables the gleam GL API in texturetime-wgpu29
for private object creation and OpenGL constants; the facade crate does not
depend on gleam directly.

Phase 14 calls CGLTexImageIOSurface2D only inside the private macOS
texturetime-wgpu29 backend implementation. It still does not call CoreVideo
OpenGL ES texture cache APIs, does not perform blits or producer writes, and
does not expose GL object names outside the crate.

Phase 15 implements a private macOS GL producer blit from the current
GL_READ_FRAMEBUFFER into the texturetime-owned IOSurface-backed GL target.
It does not make the resource safe for wgpu reads. After a successful GL blit,
the resource enters GlWritePendingWgpuSync. A future phase must establish GPU
synchronization before wgpu reads.

The source framebuffer id is not accepted by texturetime. The GL producer must
bind the desired source to GL_READ_FRAMEBUFFER before calling the private blit
operation. The destination is always the full texturetime-owned target surface;
partial destination writes are deferred to a later phase.

Phase 15 does not use glFlush, glFinish, GL fence objects, MTLSharedEvent, CPU
readback, or staging buffers. AccessTracker is used only for CPU-side API
ordering and does not make GL writes visible to wgpu.

GL target creation temporarily mutates current GL binding state. The
implementation saves and restores framebuffer and texture-rectangle bindings as
part of target creation. During creation, callers should still treat the
current GL context as temporarily owned by texturetime.

GL object cleanup is tied to the borrowed GleamGlContext. The private target
owner deletes its framebuffer and texture in Drop, relying on the
CurrentGlContextToken contract that the compatible context remains current for
the lifetime of the GleamGlContext. No explicit public destroy API exists.

## Platform Plan

macOS:

- Binding path: CGLTexImageIOSurface2D
- Texture target: texture rectangle
- Requires a current GL context token
- Requires CGLGetCurrentContext to return a non-null current context
- Creates a private GL texture and framebuffer
- Checks framebuffer completeness before returning a target owner
- Provides a private full-surface color blit from current GL_READ_FRAMEBUFFER
- Marks the resource GlWritePendingWgpuSync after a successful blit
- Texture rectangle coordinate and sampling semantics are a future API note

iOS:

- OpenGL ES IOSurface binding is deferred
- Phase 14 returns an unavailable/deferred preflight state instead of guessing an API path

## Readiness

GL write target readiness means ready to create a GL write target. It does not
mean a producer write has happened, and it does not prove GL/wgpu GPU
synchronization.

Ready preflight requires:

- private Apple resource lifecycle is WrappedForWgpu
- resource ownership is TextureTimeOwned
- resource initialization is Initialized
- macOS binding path is planned
- current GL context evidence exists
- CPU-side access state is Idle when an AccessTracker is supplied
- synchronization is planned
- CPU fallback is false

Readiness is not final shared texture readiness. A created private GL write
target still needs per-frame GL/wgpu GPU synchronization before the resource can
be Ready.

## Producer Blit

The Phase 15 blit operation is crate-private and macOS-only. It:

- requires the private target lifecycle to be WrappedForGl
- requires ResourceInitialization::Initialized
- requires CrossApiSyncState::Clean before the blit
- acquires an AccessTracker GL write permit
- preserves GL draw/read framebuffer binding state
- binds the private target FBO as GL_DRAW_FRAMEBUFFER
- leaves the current GL_READ_FRAMEBUFFER as the source
- performs a color-only full-surface destination blit
- checks GL error state after the blit
- sets CrossApiSyncState::GlWritePendingWgpuSync on success

The operation is not a synchronization primitive. The private wgpu texture must
not be read until a later backend synchronization phase clears the pending state.
