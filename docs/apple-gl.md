# Apple GL Write Target

Apple GL write target plan:

- Phase 13 defines recipe and preflight only.
- It does not create GL textures or framebuffers.
- macOS planned path is CGLTexImageIOSurface2D.
- iOS OpenGL ES IOSurface binding is deferred.
- GL context currentness is represented by texturetime-gleam's CurrentGlContextToken.
- The GL write target will write into the same IOSurface-backed storage already wrapped privately for wgpu.
- CPU fallback is not allowed.

The Apple GL recipe lives in texturetime-wgpu29 because the IOSurface-backed
resource owners are private to that crate.
The dependency on texturetime-gleam is optional and only used to prove that a
Servo-compatible current GL context token exists.

Phase 13 does not call CGLTexImageIOSurface2D, CoreVideo OpenGL ES texture
cache APIs, or any GL object API. It only records the planned binding path,
texture target, and preflight state for a later implementation phase.

## Platform Plan

macOS:

- Binding path: CGLTexImageIOSurface2D
- Planned texture target: texture rectangle
- Requires a current GL context token
- Requires a framebuffer object in a later phase
- Requires the producer to write the full surface

iOS:

- OpenGL ES IOSurface binding is deferred
- Phase 13 returns an unavailable/deferred preflight state instead of guessing an API path

## Readiness

GL write target readiness means ready to create a GL write target in a later
phase. It does not mean a GL texture or framebuffer exists.

Ready preflight requires:

- private Apple resource lifecycle is WrappedForWgpu
- resource ownership is TextureTimeOwned
- resource initialization is Initialized
- macOS binding path is planned
- current GL context evidence exists
- CPU-side access state is Idle when an AccessTracker is supplied
- synchronization is planned
- CPU fallback is false

Readiness is not final shared texture readiness. A future GL write target still
needs per-frame GL/wgpu GPU synchronization before the resource can be Ready.
