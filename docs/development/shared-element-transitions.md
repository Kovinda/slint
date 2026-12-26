# Shared elements across native windows

SC-D1 design review for the standalone Windows fork, based on the Kirameki
SC-B4 and SC-B5 experiments. This document proposes internal behavior for
MEDIA-B-API. It adds no [public API](public-api.md).

## Decision

Keep a third, transparent window for the duration of a transition. The
original items stay in their component trees. Slint moves their shared
visual between two laid-out rectangles. The application controls when
the destination opens and when the source can close.

The SC-B5 demo moved the popup shell and cover together. Give applications
an optional, bounded companion layer below the moving image, driven by the
same progress. Exclude the shared image from that layer. A plain image
transition needs no companion. Keep media decoding, flyout layout, glass,
and dismissal policy in the application.

## Ownership

- A UI-thread coordinator owns a group of weak endpoint registrations.
  Match a group, element key, and explicit pair of windows. Require one
  visible or staged endpoint per side. Two windows may share a key.
  Two matches on one side make the request ambiguous.
- Each request gets a transaction number. Each registration has a lifetime
  token. Each content replacement increments a generation. Check all three
  before applying layout, frame, or presentation callbacks. A video frame
  advances a sequence number within its generation.
- The coordinator owns the temporary window, paint suppression leases,
  animation, and frame references. Suppression affects paint only. Keep
  layout, focus, input, and accessibility on the real windows. The overlay
  takes no focus, hit tests, accessibility nodes, or taskbar entry. Keep it
  above the pair only while the pair can safely own that stacking position.
- Endpoint content outside the transition follows application policy.
  For example, the bar can show its thumbnail again with the popup open.
  Suppress duplicate paint only for the visual being transferred.

## Coordinate and animate

Read both rectangles after layout. Apply local transforms and clips, map
each through its own scale and client origin to physical desktop pixels,
and keep signed fractional coordinates. Bound the entire path including
shadow, lift, rotation, and overshoot. Round the union outward once.
Subtract its origin and divide by the overlay scale to draw. Reject unsafe
allocations, unsupported transforms, and routes across monitors in v1.
Keep native bounds fixed throughout travel.

Use one Slint spring for position, size, corner radius, crop, opacity, and
companion progress. Start with the demo's 420 ms and spring(0.25). Let the
application supply timing. Preserve position and velocity on retarget.
Clamp invalid sizes, crop, opacity, and radii. Recompute a moved target
only if it fits the original bounds and scale. On DPI change or a larger
route, settle immediately at a valid endpoint. Reduced motion bypasses
surface creation.

## Trace the handoff

1. **Open.** The source owns paint. Stage the destination for layout and
   prepare the overlay with matching content. Keep the source visible until
   the overlay has drawn its first matching frame. Then suppress endpoint
   paint and run the spring. The overlay owns the moving visual.
2. **Land.** Enable destination paint under the overlay. Wait for a
   successful draw and swap for this transaction, endpoint, generation,
   and at least the requested frame sequence. Keep that requested sequence
   fixed while newer frames arrive. Clear the overlay after acknowledgment,
   release both leases, and report completion once. Closing swaps the roles.
3. **Reverse.** During preparation, cancel and keep the source. During
   travel or landing, invalidate the pending landing acknowledgment,
   retain the current frame stream and spring state, and redirect toward
   the source. Reapply suppression before leaving the old target. After
   completion, start a fresh transaction.
4. **Changed artwork.** Cancel the old generation and drop late frames.
   Restore the requested surviving endpoint with its current artwork or
   placeholder. Never land old pixels on a new track. A new flight needs
   a new request.
5. **Duplicate ID.** Reject ambiguous matches before acquiring leases.
   If a duplicate appears in flight, cancel without choosing a new match.
   Restore the registered survivors and let the ordinary window change run.
6. **Missing destination.** Allow one bounded layout wait with the source
   visible. On expiry, return control to the ordinary open or close path.
   A missing source also skips travel.
7. **Window destruction.** Invalidate its token immediately. If only the
   source dies, reveal the destination. If only the destination dies,
   restore the source. If both die, release all resources. Overlay loss,
   focus loss, device loss, and acknowledgment timeout use the same
   idempotent cleanup. Prefer the requested surviving endpoint.

The [core drag image](../../internal/core/window.rs) belongs to one window.
Keep cross-window matching above the backend. Let the Windows backend own
native placement and the renderer report successful submission. The
[Skia notifier](../../internal/renderers/skia/lib.rs) alone cannot certify
success. Check the [OpenGL swap result](../../internal/renderers/skia/opengl_surface.rs).
Even a successful swap cannot prove atomic desktop composition. Allow a
brief overlap of identical aligned pixels at handoff and check for gaps
with independent captures.

## Supply pixels

Start with a single bounded snapshot of an eligible item before suppression.
Freeze pixels during travel. For live images, let one producer supply the
latest frame to all surfaces. Advance motion independently of video rate.
Use a bounded queue and discard superseded frames. Never wait for decode
on the UI thread.

Use shared CPU pixels with per-context uploads as the baseline. The
[borrowed texture contract](../../internal/core/graphics/image.rs) rules
out passing a raw GL name between independent contexts. Enable native
sharing only with compatible devices, per-context registrations, and
serialized access. Retire each slot after all consumers finish and release
registrations on the owning context before destroying it. Fall back to
bounded uploads, then a valid snapshot, then ordinary window behavior.
Keep arbitrary live subtrees and compositor-specific alternatives separate.

## Standalone acceptance for subsequent work

- Repeat the SC-B5 live round trip at 125% on Iris Xe. Compare cold and
  warm starts, rapid reversals, and landing captures. Measure frame gaps,
  CPU, GPU, memory, and idle wakeups against the same clip. Check whether
  multiple blocking swaps stall the spring. Scope any pacing changes to
  the transition and restore previous settings.
- Exercise every trace above, including stale callbacks after teardown,
  negative origins, clipped items, mixed DPI rejection, and reduced motion.
  Verify input passes through and focus stays with the application.
  Require no remaining overlay, timer, frame lease, or suppression at rest.
- Repeat with a calendar icon moving into a header using a snapshot and
  no companion. A changing chart image can exercise live mode independently
  of video. Neither fixture should require media types in Slint.
