# Procedural Shader fixture

Run the fork viewer from the Slint root with the Skia OpenGL backend.

```powershell
cargo run --locked -p slint-viewer --bin slint-viewer --no-default-features --features backend-winit,renderer-skia-opengl -- --backend winit-skia-opengl --screenshot card.png tools/viewer/tests/shader/card.slint
```

[The test card](card.slint) should show a rose gradient and a gold spot over blue. The three green strips below are intentional fallbacks for an invalid binding, a compile error and missing images. The last case reuses the valid lens program. Changing the root phase changes both upper panels. See [the generated Rust test](../../../../api/rs/slint/tests/procedural_shader.rs).

## Using Shader

Supply a literal local path to a trusted UTF-8 .sksl file, relative to the declaring Slint file, up to 64 KiB. The compiler embeds it and tracks it as a dependency. Do not put source text in runtime configuration. The element paints its own rectangle and accepts no children. Use a fallback brush so a missing renderer capability or invalid program preserves contrast.

```slint
Shader {
    source: "bands.sksl";
    color0: #341558;
    color1: #f97e87;
    progress: root.phase;
    fallback: #341558;
}
```

Declare only the inputs used by the program. Coordinates are local physical pixels with the origin at the top left. Return premultiplied RGBA from `half4 main(float2 p)`.

| SkSL names | Type and behavior |
| --- | --- |
| size, scale | float2 pixel dimensions and float pixels per logical pixel |
| progress, time, intensity | float, respectively clamped to 0 through 1, caller-supplied seconds and strength. Intensity defaults to 1. No automatic timer. |
| value0 through value3 | Auxiliary float properties, initially zero |
| color0, color1 | layout(color) uniform half4. Inputs are unpremultiplied. |
| image0, image1 | uniform shader from an image property. Sample using pixel coordinates. Outside pixels are transparent. |
| image0Size, image1Size | float2 decoded pixel dimensions. Declare the corresponding image slot too. |

See [bands](bands.sksl) and [lens](lens.sksl) for examples. Skia validates reflected declarations and binds by offset and child order. Unsupported slots, arrays, missing required textures and nonfinite values fall back. Draws above 4,194,304 physical pixels also use fallback. Each renderer retains up to 32 recently used programs including failures and clears them with its graphics caches. The program cache never holds the live images or properties. A failed program reports once per entry on stderr. The cache covers SkSL RuntimeEffect compilation only. GPU pipeline compilation and per-draw shader creation are separate costs.

## Filtering children with ShaderEffect

[EffectCard](effect.slint) uses [shift.sksl](shift.sksl) with a cropped transparent source. The wrapper accepts the same reactive controls and two optional images as Shader. Declare `uniform shader content` and sample `content.eval(p - contentOrigin)` with `uniform float2 contentOrigin` to preserve alignment. The origin is the top left of the captured child bounds in local physical pixels. Subtract displacement before sampling to move the image in the positive direction. Use `scale` to convert logical distances to pixels.

The wrapper bounds limit both capture and output. Leave room inside for displaced pixels. A parent clip limits the final draw. Child clips render into the cached texture, so a shift cannot reveal ink outside those clips. The effect changes paint only. Input keeps its original coordinates. Set opacity on the wrapper for a single fade over the result.

Child paint and geometry invalidate the cached texture. A change used only by the filter reuses it. Nested effects render inside out. The compiled program cache distinguishes a wrapper from a leaf even if they use the same file. Programs with missing content, unavailable inputs, an invalid declaration or an unsupported renderer preserve the unfiltered children. A subtree containing backdrop blur also bypasses the filter, including when the blur is conditional. Keep desktop material outside a filtered content group.

Run the same viewer command with `effect.slint`. Compare the default with `--load-data` pointing to JSON containing `{"phase":1,"motion":0}` and then `{"phase":1,"motion":1}`. Expect the text and wave to shift 40 logical pixels, the translucent red block to move another 32 when motion changes, and the green blur and amber fallback to stay fixed. The missing-content diagnostic for bands.sksl is intentional. For scale testing omit the explicit backend and set SLINT_SCALE_FACTOR to 1, 1.25 or 1.5 in the headless viewer. Confirm the PNG widths are 320, 400 and 480 before comparing.
