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

## Phase 1

Phase 1 defines the API contract and pure Rust types only. It intentionally does
not create GPU resources, load GL functions, call wgpu-hal, or expose native
handles. `SharedTextureBuilder::build` validates descriptors and then returns a
`NotImplemented` error until backend interop is designed in a later phase.

`Cargo.lock` is intentionally not committed in Phase 1 because this workspace is
library-crate centered and has no binary or integration application to pin yet.
That policy should be revisited if examples, tools, or application crates are
added to the workspace.
