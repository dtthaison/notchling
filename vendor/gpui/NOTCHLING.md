# GPUI 0.2.2, patched

This is the published `gpui` 0.2.2 crate (Apache-2.0, `LICENSE-APACHE`), with its examples and
tests left out of the manifest, used through `[patch.crates-io]` in the workspace `Cargo.toml`.

## The changes

The first is a crash fix, the second a small addition, the third a wrapping fix, the fourth a cursor fix, the fifth, sixth and seventh are about memory.

### Measure closure

`src/elements/text.rs`, `TextLayout::layout`: the measure closure now clones the element's runs
on every call (`let mut runs = base_runs.clone();`). Upstream truncated the captured runs in place
(`LineWrapper::truncate_line`), so when Taffy measured the same text a second time at another
width, as it does during a window resize, the already shortened runs no longer matched the newly
truncated text. A run boundary landed inside a multi-byte character (the "…" suffix, or
Vietnamese text) and `MacTextSystem::layout_line` panicked slicing the string. Every label cut
with `.elide()` (`notchling_kit::ui`) took this path. Crash reports `notchling-app-2026-11-11-0111*.ips`.

### Where the file picker opens

`PathPromptOptions` has a new `directory: Option<PathBuf>`, and the macOS `prompt_for_paths` sets it with `setDirectoryURL:` before opening the panel (`src/platform.rs`, `src/platform/mac/platform.rs`). Every other platform ignores it. Upstream 0.2.2 can't choose the folder a picker opens in; Notchling's SSH Key picker starts in `~/.ssh`. Callers that don't care pass `None`.

### Vietnamese words wrap whole

`src/text_system/line_wrapper.rs`, `LineWrapper::is_word_char` also counts Latin Extended Additional (U+1E00 to U+1EFF: ạ, ả, ặ, ộ, ữ…) and combining diacritical marks (U+0300 to U+036F) as word characters. Upstream treated them as break points, so Vietnamese text wrapped by GPUI broke inside words ("nh|ững", "ho|ặc") in the notch's question card and every other plain text element (issue #105).

### Pointing hand in a background pop-up

A `WindowKind::PopUp` window sets the cursor on mouse moves even when it is not the key window (`Window::reset_cursor_style`, `cursor_applies` in `src/window.rs`), and its tracking area has `NSTrackingCursorUpdate` with a `cursorUpdate:` that re-sets the current cursor (`src/platform/mac/window.rs`), because macOS gives the cursor of a background app to the view only with such a tracking area (issue #149). A redraw never sets the cursor of an inactive pop-up; only mouse events do, and the exit of the mouse forgets the element it was over so the next entry sets the cursor again.

### Memoryless path texture

`src/platform/mac/metal_renderer.rs`, `update_path_intermediate_textures`: on a GPU of Apple family 7 or later (`supportsFamily:`, asked of the device; a virtual machine's GPU answers yes to older families) the 4x MSAA path texture is `Memoryless` with usage `RenderTarget`, so it takes no memory (it took 13 MB per 1000 x 800 window); elsewhere it stays `Private` as upstream. It holds only while the one pass that uses it (`draw_paths_to_intermediate`) loads with `Clear` and stores with `MultisampleResolve`: a `Load`, `Store` or `StoreAndMultisampleResolve`, or any read, blit or sample of it, breaks on these GPUs (issue #510). When a frame that used it ends with status `Error` (too much geometry for one pass), the renderer switches to `Private` for good and the next frame step presents the kept scene again.

### Path textures only while they are needed

`src/platform/mac/metal_renderer.rs`: upstream made both path textures on every resize and kept them for the life of the window. `update_drawable_size` now only drops them, and `draw_primitives` makes them at the first path of a frame (`ensure_path_textures`, which also compares the size). Upstream's draw answered a missing texture with "scene too large", which doubles the instance buffer all windows share; without a size to draw at, the paths are now skipped. `src/platform/mac/window.rs`, `seen_on`: each time the display link starts, resumes or stops for a change of visibility, a window that can't be seen drops them, also after a `displayLayer:` that drew while it was covered (issue #510).

### Texture counter and windowless rendering

`Window::texture_bytes` (and `MetalRenderer::texture_bytes`, `MetalAtlas::texture_bytes`, the `TextureBytes` type in `src/platform.rs`) sums `allocatedSize` of the path textures and the atlas. Behind `test-support`, `src/platform/mac/offscreen.rs` (`OffscreenRenderer`) draws paths and quads into a texture without a window; for it, `draw_primitives` and `new_command_encoder` take the target texture instead of the drawable.

### One display link over many resizes

`src/platform/mac/window.rs`, `display_layer`: the window's display link is stopped for the draw and started again (`WindowDisplayLink::pause` and `resume` in `src/platform/mac/display_link.rs`). Upstream dropped it and made a new one, and `Drop for DisplayLink` forgets the `CVDisplayLink` on purpose (releasing it crashed on its own thread) and never releases its dispatch source, so every resize step of every window leaked both; the notch's window resizes each time it opens and closes (issue #510). `resume` still makes a new link when the window is on another display, and none when it is hidden or covered. `DisplayLink` knows whether it runs, so a start or stop too many does nothing: resuming a dispatch source twice crashes. A change of visibility, of screen or of the key window still makes a new link, as upstream. Behind `test-support`, `OffscreenDisplayLink` (`offscreen.rs`) drives the same code without a window and counts the links made (`crates/app/tests/all/display_link.rs`).

## Leaving the patch

When a newer `gpui` on crates.io fixes the first, offers a start folder for the picker, wraps Vietnamese words whole, sets the cursor in a background pop-up, keeps no memory for the path texture and keeps one display link over resizes (the counter and the windowless renderer and link then need another home or go with their tests), bump the version in `crates/app` and `crates/kit`,
remove `[patch.crates-io]` and delete this folder.
