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

Declare a string property named `css-class` for classes and `css-state` for states.
Use space-separated values.
Bind state to a control's live input, for example
`property <string> css-state: touch.has-hover ? "hover" : "";`.
The recognized states are `hover`, `pressed`, `disabled`, and `focus`.
The compiler generates ancestry from actual placement; no selector paths are authored in Slint files.

This first implementation only styles `Text.color` with `#RRGGBB` or `#RRGGBBAA`.
It layers the stylesheet over the declarative color binding.
Two-way color bindings aren't overridden.
It doesn't define CSS inheritance, automatic pseudo-classes, layout declarations,
or browser compatibility.

Run the Rust integration test with:

```sh
SLINT_ENABLE_EXPERIMENTAL_FEATURES=tree-css cargo test -p slint --test tree_css
```
