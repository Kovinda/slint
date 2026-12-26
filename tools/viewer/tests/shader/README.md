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
