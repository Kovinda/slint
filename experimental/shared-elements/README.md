# Shared elements between Slint windows

This experimental Rust crate runs with the matching compiler, core, Winit
backend and Skia OpenGL renderer in this fork. It targets Windows x64.
It doesn't change the stable Slint Rust API. Rebuild generated components
together with the runtime because the internal Layer layout changes.

## Try the two-window sample

Run these commands from this directory on a Windows desktop.

```powershell
$env:SLINT_BACKEND = "winit-skia-opengl"
cargo test --release --lib
cargo run --release --bin demo -- --script --crop
cargo run --release --bin demo -- --video C:\clips\example.mp4
```

Click the bar to expand or reverse. Click the panel to return and the
bar's × to quit. With no video argument the demo captures a composed
calendar tile. The optional video example requires ffmpeg on PATH and
loops one muted decoder with a three-frame bounded channel. The library
has no decoder dependency. Add `--script` to exercise the SC-B5 timing
sequence or `--stress` for pause, cancellation, replacement, movement
and duplicate registration. Use `--loss` to hide and re-show a window,
inject a scale change and exercise an unsupported renderer. Use
`--destroy` alone to drop the destination. Set `SLINT_TRACE_FLIGHTS=1`
to log successful swap times in microseconds from the start of each request.
Add `--warm` to stage the overlay after startup. This moves part of the
first allocation earlier. It does not guarantee instant first paint.

## Declare endpoints

Place one marker per participating window around the content. Give both
the same nonempty key. The marker defines the capture bounds. Include
any desired shadow padding inside it. Keep IDs unique within each tree,
including conditional components that remain instantiated.

```slint
SharedElement {
    transition-id: "art";
    transition-radius: 10px;
    width: 56px;
    height: 40px;
    Image { source: root.frame; image-fit: cover; }
}
```

The [demo](src/demo.slint) uses different endpoint sizes. It places a
second, independently captured marker behind the artwork for the shell.
Keep the shell and artwork as siblings to avoid capturing the art twice.
The coordinator sets the read-only `transition-suppressed` output during travel.

## Start and control a flight

On the UI thread, stage both windows at their final positions with layout
complete. Keep the arriving content transparent until registration.
The explicit window pair scopes the ID. Call `Transition::begin` with
the source, destination, options, optional frame and completion closure.
See [the Rust example](src/bin/demo.rs) for wiring.

- Optionally call `Transition::prewarm` after both windows draw their first
  frame. This creates an empty return surface for an imminent interaction.
- On success, enable destination paint immediately. The lease suppresses
  its marker while the overlay prepares. Keep the handle until settlement.
  In the callback apply the app's final visibility using the returned side.
  Use weak handles to avoid retaining destroyed windows.
- On an immediate error, apply the ordinary window change. No callback
  runs in that case. Retry a missing layout after a real layout event.
- Pass `None` to snapshot only the marked source children once into a
  bounded Skia raster target, scaled up for the larger endpoint. Text, shapes, and ordinary images work here.
  Use CPU-backed images for live content. An OpenGL texture name from one
  independent context has no portable meaning in another.
- For live mode, supply a nonempty frame and offer monotonically increasing
  sequence numbers with `update`. Keep the endpoints on the same stream.
  Pause by withholding frames. A higher generation cancels the transaction.
  Use embedded CPU pixel buffers up to 8,388,608 pixels. The coordinator keeps one current image. The producer owns backpressure.
- Call `reverse` to retarget the existing Slint spring. Dropping the handle
  or calling `cancel` releases the flight. Completing twice is harmless.
  Avoid holding a mutable application borrow across a call that can finish
  synchronously.

## Drive the overlay from a host animation

Use `Transition::begin_driven(from, to, options, frame, ready, done)` when
another component owns the animation. Existing `begin` callers keep the
autonomous spring. Both paths use the same overlay pool and swap checks.

1. Keep both endpoints at their final layout positions. Start the host
   animation in the one-shot `ready` callback after the source suppression
   swap. This avoids skipping the opening frames on a cold mount. If the
   host already runs, submit samples immediately. Only the latest survives
   preparation. If the transition ends before readiness, handle the ordinary
   UI state in `done`. Capture weak handles in both callbacks.
2. On each host animation change, call `drive(phase)` on the UI thread.
   Use the same shaped phase as the popup. Zero always means the original
   source and one the original destination. For a new popup-to-bar flight
   use `1 - expansion`. Keep this mapping through reversals. The overlay
   uses one clamped sample for position, size, corner radius, clipping and
   companion opacity. Nonfinite input is rejected. Equal samples are free.
3. To change direction, call `retarget(side, full_duration)`. Start the
   host's next segment at its current value. For example, returning from
   0.25 to the source with a 380 ms full close takes 95 ms. Retargeting to
   the destination from there with a 520 ms full open takes 390 ms.
   If the host already computes the remainder, call `reverse()` once per
   direction change instead. Reversing before the overlay takes ownership
   settles back at the source.
4. Submit the exact endpoint and let the normal swap acknowledgments finish.
   The overlay doesn't poll between samples. Live frames still redraw and
   the bounded safety timeout still applies. Set `options.duration` to the
   longer direction's duration. Cancel if the host abandons the animation.

## Lifecycle

```text
mount -> prepare -> overlay swap -> source suppression swap -> fly
fly -> final overlay swap -> destination swap -> release
```

The first transparent swap establishes the native handle. The overlay draws
the source pixels before the original disappears. It stays at the source
until the outgoing window swaps without its original. A reversal during
that wait changes the goal. A reversal during landing first suppresses the
newly visible endpoint and waits for its swap.

Update both endpoints with the same image on the UI thread before calling
`update`. Continue through landing. The coordinator tags each content draw
with the stream generation, sequence and lease epoch. A newer frame
supersedes outstanding content acknowledgments. The overlay stays until the
arriving window swaps with the current lease. The coordinator cannot inspect
an application's image bindings or guarantee desktop scanout. Only a
successful OpenGL swap signals the lease. A
bounded watchdog handles missing acknowledgments. Cleanup restores paint,
releases image references and parks at most one transparent return surface
for three seconds. Call `Transition::release_idle()` when shutting down or
when keeping a surface warm would be inappropriate. A subsequent endpoint
draw restores normal swap pacing.

On an interactive Windows desktop, run the delayed acknowledgment regression
with `SLINT_BACKEND=winit-skia-opengl` and
`cargo test --locked --lib delayed_swaps -- --ignored`. It holds actual swap
callbacks, changes the live frame during preparation and landing, then
reverses and replays a stale callback. It checks suppression, single
completion and release of both endpoint leases.

The overlay receives no keyboard focus or mouse input. The host retains
input, accessibility, dismissal and stacking policy for the real windows.
Keep a staged popup from intercepting clicks while transparent. No global
registry or persistent animation timer is needed.

## Limits

Use one stationary monitor at a common scale. Routes are bounded to 4096
pixels per dimension and 4,194,304 pixels total. Translation, positive
axis-aligned scaling and rectangular ancestor clips are supported. Reflow,
monitor changes and unsupported transforms should take the ordinary path.
Only the fork's Windows Skia OpenGL backend signals the lease. Other
platforms and windows without a successful OpenGL swap return Unsupported. Do not depend on live subtree migration,
native shared textures, desktop capture, backdrop filters or a persistent
overlay pool beyond the return interval. See the [design](../../docs/development/shared-element-transitions.md).

## Verify uploads and context recovery on Windows

Run from this directory. Use a local video path. The demo converts the
clip to 512 × 288 RGBA frames, the only textures of that size in this fixture.

```powershell
$env:SLINT_BACKEND = "winit-skia-opengl"
$clip = "C:\clips\example.mp4"
cargo run --release --locked --features gl-probe --bin demo -- --script
cargo run --release --locked --features gl-probe --bin demo -- --script --video $clip
cargo run --release --locked --features gl-probe --bin demo -- --script --video $clip --force-gl-loss
```

The optional probe counts Skia's WGL calls to `glTexImage2D` and
`glTexSubImage2D`. Null allocations without an unpack buffer, other texture
sizes, pending GL errors and transfer errors have separate counters. The
calendar control must record zero video transfers. The video test requires
successful full-size transfers and swaps on all three windows. Values count
API submissions. They cannot reveal private driver copies or physical bus
traffic. The probe reads GL error state and adds overhead. Omit the feature
for ordinary rendering and timing measurements.

With `--force-gl-loss`, each window must first submit at least four video
uploads. During an active transition the test abandons its Skia direct
context. The renderer rebuilds the GL context on the existing window
surface, discards context-local caches and redraws. The test requires a
distinct WGL handle, new uploads and successful swaps for every replacement.
Roles 0, 1 and 2 are the bar, popup and overlay. The test runs inside the
demo and never resets the display adapter. It covers recoverable context
loss while the native surface remains usable. It does not exercise device
removal or a failed attempt to bind a replacement.

## Masked artwork and foreground controls

Start with `Options::new("cover")`. Omitting both new fields keeps the normal
image path. For an immersive popup, use a full, uncropped image as the frame
and match the endpoint styling to the masks.

```rust
let thumbnail = CoverMask::opaque();
let hero = CoverMask { fade_bottom: 0.38, shade: 0.52, ..CoverMask::opaque() };
options.masks = Some((thumbnail, hero));
options.foreground = Some(("controls", Side::Destination));
```

All mask fields are finite fractions in 0..=1. Focus X/Y selects which
part of the aspect-fill overflow to crop. Top and bottom fades are fractions
of the full height. Shade darkens the top and falls off over the upper 45%.
Opacity multiplies premultiplied color and alpha. The masked path clamps
spring overshoot and interpolates crop, shape and mask before clipping.
For a new return flight swap the masks and use the source side for controls.
Keep the original order when reversing an existing flight.

Use distinct, already rendered sibling markers for the optional companion
below the artwork and the transparent foreground above. Both are still
snapshots. Controls remain at their measured size and fade in from 45% to
85% of expansion. Keep fixed-edge gradients out of the controls snapshot.
Use the moving cover shade instead to avoid a seam across the image. Both layers count toward the fixed
4096-pixel per-axis and 4 Mi-pixel route limits. The Skia renderer caches
the primary embedded image per shader item across uniform-only redraws.

Run the Windows Skia OpenGL demo with
`cargo run --locked --features gl-probe --bin demo -- --script --mask --video <clip.mp4>`.
