# Experimental tree CSS

Build with `SLINT_ENABLE_EXPERIMENTAL_FEATURES=tree-css`.
After creating a component, pass a stylesheet to `slint::set_tree_stylesheet`.
The stylesheet applies to all opted-in components on the thread's Slint context.
Pass an empty string to remove the stylesheet.
An invalid stylesheet leaves the previous sheet active.

```css
Text { color: #f9f9f9; }
.device:hover > DeviceControl #caption { color: #bbbbff; }
```

Selectors use authored element ancestry, including component instances,
before the compiler transforms the renderer's tree.
This experiment supports type names, Slint IDs, classes, states,
descendant and direct-child combinators, and comma-separated selector lists.
ID specificity wins over class and state specificity, then type specificity.
Later rules win ties.

Set `css-class` to a space-separated list of classes.
Elements exposing input state provide hover, press, disabled, and focus state.
A wrapper with one direct touch area also picks up its hover and press state.
Use the optional `css-state` string binding to supply custom states.
The recognized states are `hover`, `pressed`, `disabled`, and `focus`.
The compiler generates ancestry from actual placement; no selector paths are authored in Slint files.

Style colors, gradients, font properties, and borders.
Declare `property <bool> css-layout: true;` on an element to opt its
explicitly bound size, padding, and spacing into stylesheet overrides.
Do not opt in on controls that depend on compile-time size constraints.
Supply host palette names when compiling a sheet with `Stylesheet::parse_with_variables`.
The stylesheet overrides declarative bindings without replacing them.
Two-way bindings aren't overridden.
It doesn't define CSS inheritance or browser compatibility.

Composite controls can declare a string property named `css-context`.
The compiler binds it to the authored element path instead of directly overriding
the control's properties. A host adapter can use `Stylesheet::resolve` to apply
the cascade to the control's logical property groups.

Run the Rust integration test with:

```sh
SLINT_ENABLE_EXPERIMENTAL_FEATURES=tree-css cargo test -p slint --test tree_css
```
