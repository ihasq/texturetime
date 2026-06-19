# texturetime

texturetime is a wgpu-first shared texture builder for GL producers.

It does not import arbitrary existing GL textures.
It creates or owns backend-compatible shared targets that GL can write into
and wgpu can read from, without CPU readback.

The public API is a shared texture builder, not an existing GL texture importer.
It is not a crate for cross-platform conversion of an arbitrary `GLuint texture`
into a `wgpu` texture.

## Position

texturetime is designed around targets owned or created by the crate. A GL
producer writes into those backend-compatible targets, and a wgpu consumer reads
from them without CPU readback.

- CPU readback fallback is not provided.
- Unsupported backends or unsupported platform extensions return `Unsupported` errors.
- The target wgpu backends are currently `Vulkan`, `Metal`, and `Dx12` only.
- wgpu's OpenGL backend is out of scope.
- GL producers are handled through the OpenGL wrapper crate that Servo depends on.
- Unsafe native interop is contained inside this crate in later phases.
- The public API is a shared texture builder, not an existing GL texture importer.

## Non-goals

- Importing arbitrary existing GL textures by GLuint alone
- Providing a CPU readback fallback
- Supporting wgpu's OpenGL backend
- Abstracting over all possible OpenGL implementations
- Replacing wgpu-hal

## Versioning policy

texturetime follows versioned adapter crates for wgpu integration.

A crate such as texturetime-wgpu29 is tied to the wgpu 29 / wgpu-hal 29 type
universe. This avoids mixing wgpu-hal types from different crate versions.

The core crate does not depend on wgpu or wgpu-hal.

texturetime does not attempt to implement its own HAL. It uses the wgpu device
supplied by the importing application and keeps wgpu-hal usage inside versioned
adapter crates.

The façade crate exposes adapter crates through feature names that include the
wgpu major version, such as `wgpu29`. Future adapters such as `wgpu30` should be
added as separate crates instead of widening an existing adapter crate across
multiple wgpu type universes.

## Safety

Unsafe native interop invariants are documented in [docs/safety.md](docs/safety.md).
Backend implementation boundaries are documented in
[docs/backend-contract.md](docs/backend-contract.md).
The first planned Apple backend recipe is documented in
[docs/apple-metal.md](docs/apple-metal.md).
Apple wgpu wrapping preflight is documented in
[docs/apple-wgpu-wrap.md](docs/apple-wgpu-wrap.md).
Apple GL write target planning and private macOS target creation are documented in
[docs/apple-gl.md](docs/apple-gl.md).
Current public API status is documented in
[docs/public-api.md](docs/public-api.md).
The macOS Apple path currently has private internal construction and
frame/present plumbing, but the public `SharedTexture` API is still not
implemented; this is not public API yet.
The private macOS Apple construction path now has a sound internal ownership
model, but the public `SharedTexture` API is still not implemented.

## Experimental macOS Apple Facade

The `experimental-macos-apple` feature exposes a narrow macOS-only façade over
the private Apple path. This is experimental macOS-only API. It is not the final
cross-platform `SharedTextureBuilder` API.

```rust
let mut shared = MacosAppleSharedTexture::new(
    &wgpu_adapter,
    descriptor,
    &gleam_context,
    ResourceConstructionConfig::default(),
)?;

// Caller has bound the desired GL source to GL_READ_FRAMEBUFFER.
shared.present_current_gl_read_framebuffer(
    &wgpu_adapter,
    &surface,
    &queue,
    surface_frame_config,
)?;
```

The caller owns and configures the wgpu `Surface`, owns the `Queue`, and binds
the GL source framebuffer before presenting. The API does not expose GL object
ids, IOSurface, MTLTexture, or wgpu texture handles.
Phase 3 defines the boundaries and probes needed before backend-specific
resource sharing can be implemented.

Phase 4 adds dry-run planning only in versioned adapter crates. It maps
`SharedTextureDescriptor` into planned wgpu descriptor fields and an interop
plan, but it does not create GPU resources.

## Phase 1

Phase 1 defines the API contract and pure Rust types only. It intentionally does
not create GPU resources, load GL functions, call wgpu-hal, or expose native
handles. `SharedTextureBuilder::build` validates descriptors and then returns a
`NotImplemented` error until backend interop is designed in a later phase.

`Cargo.lock` is intentionally not committed in Phase 1 because this workspace is
library-crate centered and has no binary or integration application to pin yet.
That policy should be revisited if examples, tools, or application crates are
added to the workspace.
