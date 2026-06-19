# Public API Status

## Phase 26 Experimental macOS Apple API

Phase 26 exposes only an experimental macOS Apple path.

- This is not the final cross-platform `SharedTexture` API.
- The generic `SharedTextureBuilder::build()` path is still not implemented.
- The public API does not expose IOSurface, MTLTexture, GL object ids, or wgpu textures.
- The caller owns the wgpu `Surface` and `Queue`.
- The caller must configure the `Surface`.
- The caller must bind the GL producer source to `GL_READ_FRAMEBUFFER` before calling the frame method.
- CPU readback fallback is not provided.

The experimental type is `MacosAppleSharedTexture`, available only on macOS
when the `experimental-macos-apple` feature is enabled. It wraps the private
Apple resource chain and exposes a narrow method that presents the current GL
read framebuffer into a caller-provided, already-configured surface.

No public raw Apple, GL, or wgpu resource handles are part of this API.
