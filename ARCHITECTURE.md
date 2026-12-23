# Fused Architecture

Fused is a native GUI framework for Rust. Developers describe interfaces in single-file `.fused` components, write application logic in Rust, and style elements with CSS. The application opens a native window and draws its own UI without a WebView, Chromium, JavaScript, or a separate frontend server.

**Project status.** The workspace defines twelve framework crates and five compiled examples under `MIT OR Apache-2.0`. Native rendering and a retained Rust UI with reactive text bindings are available in the workspace. The compiler supports the subset documented below. The remaining syntax and developer commands are design targets. Published 0.0.1 packages are placeholders.

## Running the native example

From a local checkout, run `cargo run -p fused --example native`. The [counter](crates/fused/examples/native.rs) uses the public Rust facade. It requires a desktop session and a GPU adapter compatible with Vello. On first launch the counter shows zero. Clicking the button increments it, releasing outside cancels a click, and resizing keeps the controls centered.

The application receives logical coordinates. The window layer converts physical pointer positions to logical pixels and the renderer applies the display scale once. Layout runs on resize. Pointer input requests redraws when a visual state changes.

## Current Rust runtime

The counter builds a nested tree of elements once. Each element owns a stable `NodeId`. A button handler writes a `Signal<u64>`, and a lazy `Memo` computes twice its value. `Element::bound_text` keeps a subscription alive for the lifetime of its node. Each evaluation tracks the signals and memos it actually reads. Dropping a subtree disconnects its bindings.

Updates run synchronously on the UI thread. The runtime invalidates dependent memos before delivering subscriptions. A changed string evicts only its own shaped text and requests a redraw. Unchanged labels reuse their cached glyph layout. The renderer still records and presents a full scene per frame. A change to the text or the available width can also change geometry. The renderer does not yet perform partial GPU repainting.

Run `cargo test --workspace --all-features --all-targets --locked` to include the counter interaction test.

## Reactive positioning

Fused supports relative and absolute positioning. Insets resolve against the immediate layout parent in pixels or percentages. An absolute element does not take up space in the parent's flex layout.

Use `style:top={y}`, `style:right={right}`, `style:bottom={bottom}` or `style:left={x}` on a built-in element to bind an inset to a Rust `f32` expression in logical pixels. The binding overrides that side of the stylesheet. Other sides keep their CSS values.

```svelte
<script>
    let x = state(16_f32);
</script>

<div class="surface">
    <div class="caret" style:left={x}></div>
</div>

<style>
    .surface { width: 280px; height: 80px; }
    .caret { position: absolute; top: 8px; width: 2px; height: 20px; background: #4488ff; }
</style>
```

A changed inset schedules a redraw before the next frame. An absolute, fixed-size decoration inside a clipped container can update its top and left pixel insets without a layout pass. Insets that can affect layout or scroll extents still trigger layout. The retained node moves in place, and an unmounted branch releases its subscriptions.

Text in a box with explicit pixel width and height is reshaped at its allocated width when the text changes. Text with an intrinsic dimension still triggers layout so that wrapping and neighboring elements can respond to the new size.

`style:width={width}` and `style:height={height}` accept logical pixels. They update layout while preserving the element's identity. `style:color={rgb}` on text and `style:background-color={rgb}` on containers or text accept packed `u32` RGB values. Color changes request a redraw and reuse the existing text layout.

The compiled editor-row fixture in `tests/handlers/src/App.fused` uses a keyed list for highlighted text and a positioned element for the selection. Its integration test changes both the width of the selection and the color of a text segment while preserving their retained nodes.

Text elements also accept `style:font-weight={weight}` and `style:text-decoration={(underline, strikethrough)}`. These bindings let a terminal group adjacent cells with the same text style and update an existing run when its attributes change.

## Drawing text

Vello draws shapes, and `fused-renderer` draws glyphs with its own render pass. Each glyph is fitted to the pixel grid, rasterized once for a font, size, and quarter of a pixel, and kept in a texture. By default the red, green, and blue stripes of a pixel get separate coverage. `TextSmoothing::System` does this only on Windows with ClearType and is gray elsewhere.

A frame consists of layers, each with its shapes below its text. A rectangle that covers earlier text joins the text pass. Any other shape above text starts a new layer, which costs one more Vello pass. Color glyphs, glyphs larger than 128 device pixels, and text in groups with opacity are drawn by Vello.

A font without a bold or italic face gets thicker or slanted outlines.

`TextRendering` changes the appearance of all text in a window: the smoothing (system, subpixel, or gray), the density of letters, and the way their edges are mixed with the background. Pass a signal to `Ui::with_text_rendering` and write to it at any time, or implement `Application::text_rendering`. A change of the ClearType setting in Windows applies when the window is next drawn. By default the text uses subpixels, a density of 1.4, and `TextBlending::Linear`, which mixes edges by the amount of light and thickens dark letters to keep them from fading.

## Text measurement and scrolling

Run `cargo run -p fused-reader` and resize the window. The [article](examples/reader/src/App.fused) keeps its heading outside the scrolling panel.

```css
.page { width: 100%; height: 100%; }
.reader { width: 86%; height: 68%; padding: 24px; overflow-y: auto; }
p { width: 100%; height: auto; }
```

- Dimensions default to `auto` in templates. The viewport provides a definite containing block for the root. Percentages resolve against the parent content box. Give the parent a definite height when using percentage heights. Explicit dimensions include padding.
- Taffy requests intrinsic measurements from Parley. Text wraps at word boundaries, with fallback breaks for long tokens. A changed string invalidates its own shaped glyphs. Resizing reuses glyphs and recomputes line breaks. A fixed height clips excess lines.
- A div accepts `overflow`, `overflow-x`, or `overflow-y` with one value of `visible`, `hidden`, `auto`, or `scroll`. A non-visible mode creates a clip for the container. Both `auto` and `scroll` show overlay thumbs only when content exceeds the available space. Set a constrained height for vertical scrolling or use a row with wide children for horizontal scrolling.
- Wheel and trackpad deltas go to the innermost scrollable container under the pointer. Any remaining distance propagates outward. Dragging the thumb scrolls directly. Offsets are clamped after layout changes. Drawing and pointer input use the same translated child coordinates.
- In Rust, use `Element::text_label` for measured text or override any element with `.dimensions(Length::Percent(80.), Length::Auto)`. Use `.overflow(Overflow::Visible, Overflow::Auto)` on a container. Existing explicit pixel constructors remain available.

## Compiling a single-file component

Run `cargo run -p fused-counter` to build [App.fused](examples/counter/src/App.fused). The [build script](examples/counter/build.rs) passes one component path to `fused_compiler::compile`. Cargo tracks that file. The compiler emits `fused.rs` and `fused.map` under `OUT_DIR`. The generated `app()` function builds a fresh `Ui` with independent state on every call.

The current implementation accepts the following subset.

- An optional inline script, one root element, and an optional trailing style block. A `div` lays out a centered column by default and accepts the flexbox properties listed below. Explicit sizes include padding and borders. Text elements (`h1`, `p`, `span`) accept plain text and Rust expressions in braces. A button accepts the same text and needs an `onclick={handler}` attribute. It can hold child elements instead, such as an icon and a `<p>`, and is then a row that accepts the layout properties of a div.
- Declare state with `let count = state(0_u64);` and computed values with `let doubled = derived(count * 2);`. Reference earlier bindings by name in derived values. A synchronous handler accepts zero or one typed parameter and contains ordinary Rust. See [Handlers and background work](#handlers-and-background-work).
- `<input bind:value={draft} placeholder="…" onsubmit={add} />` edits a `String` declared with `state()` or `binding()`. The binding is required, and Enter runs `onsubmit`.
- `<textarea bind:value={note} placeholder="…" />` edits a `String` with several lines. It accepts the styles of a text input. Enter starts a new line, so there is no `onsubmit`. The text wraps and scrolls inside the box, which is three lines high unless CSS sets a height.
- `<input type="checkbox" bind:checked={agreed} />` writes a `bool`. With the attribute `switch`, as in `<input type="checkbox" switch … />`, the box is drawn as a switch with a thumb. Where the value is not a signal, as in a list row, use `checked={done} onchange={toggle}`: the box shows the expression, and the handler changes the data behind it. An `onchange` handler can take the new `bool` or no argument.
- `<input type="radio" bind:group={format} value={Format::Png} />` writes its value to the signal when chosen, and is checked while the signal holds that value. Any type with `==` works. Buttons bound to the same signal form a group, even from different components. Where the choice is not a signal, use `checked={…} onchange={choose}`. The handler can take the `value` of the button or no argument. Such buttons are separate Tab stops. A radio button accepts the styles of a checkbox and is always round.
- `<input type="range" min={0.} max={1.} step={0.05} bind:value={volume} />` is a slider that writes an `f32`. The limits are expressions and can depend on state. Without them the range is 0 to 100 in steps of 1, and a step of zero allows any value.
- `<select options={names} bind:value={index} />` shows one string of a `Vec<String>` and opens a list of all of them. It writes the position of the chosen one as a `usize`. The list is drawn over the rest of the window and scrolls if it does not fit. Sliders and lists also accept `value={expression} onchange={handler}`, like `checked` on a checkbox. There are no `<option>` elements.
- `<img src="harbour.jpg" alt="…" />` shows a PNG, JPEG or WebP file. The path is relative to the component, and the file becomes part of the executable. The build fails if it is missing. An image keeps its proportions when one dimension is automatic, and shrinks to fit its container. `object-fit` accepts `fill`, `contain`, and `cover`, and `border-radius` rounds the corners. Files are decoded once, on a background thread, so an image can appear a few frames after its place. Paths computed at run time are not supported yet.
- `<canvas draw={paint} />` is painted by a Rust function or closure `Fn(&mut Canvas, Rect)`, which gets the bounds of the element. The canvas is painted again when state that the attribute reads changes. A painter that moves reads the seconds from `canvas.time()` and calls `canvas.animate()` to be called again for the next frame, or `canvas.animate_in(seconds)` where fewer frames are enough. Give the canvas a size with CSS. For a layer behind or over other elements, use `position: absolute; inset: 0`.
- `<label>` makes everything inside it part of its first control. Clicking the text in `<label><input type="checkbox" bind:checked={agreed} /> I agree</label>` toggles the box, and clicking the caption of a text input focuses it. A label is a row with an 8 pixel gap by default and accepts the layout properties of a div except `overflow`. It is the only element that mixes text and child elements.
- `disabled={condition}` on a button, an input or a list turns off the pointer, the keyboard, and Tab while the condition is true. `disabled` alone is always on.
- Tag and class selectors apply within the current component. The compiler evaluates CSS with Lightning CSS and emits numeric arguments for the Rust constructors. Colors can be translucent. Lengths use pixels. Dimensions, margins, and `flex-basis` also accept percentages and `auto`. The runtime has no CSS parser dependency. Later rules override earlier ones property by property, and class rules override tag rules.
  - Every element: `width`, `height`, their `min-` and `max-` forms, `margin`, `flex`, `align-self`, `aspect-ratio`, `display: none`, `background`, `border-radius`, `border`, `outline`, `opacity`, `transition`, and `animation`. `opacity` can depend on state with `style:opacity={…}`. Only `solid` and `none` line styles exist. A border needs a width or a style, and takes the text color by default. Edges with different borders ignore the corner radius.
  - A `background` is a color, a `linear-gradient()` or a `radial-gradient()`. `corner-shape: bevel` cuts the corners off straight at the distance of `border-radius`.
  - `transition: 0.2s ease-out` applies to the colors, the opacity and the scale of the element, whatever the state change. Names of properties, as in `transition: opacity 0.2s`, are accepted and change nothing: the element has one duration. Gradients with the same number of stops change into each other. Layout properties change at once.
  - `animation: name 0.3s ease-out` runs when the element appears, and can have a delay, a count or `infinite`, and `alternate`. `@keyframes` accept `opacity` and `transform` with `translate()`, `translateX()`, `translateY()` and `scale()`. They do not affect layout. A picture drawn with `snapshot` shows the end of animations and transitions; `snapshot_at` shows a given time.
  - Containers: `flex-direction`, `flex-wrap`, `gap`, `padding`, `align-items`, `align-content`, `justify-content`, `overflow`, and `scrollbar-color`. Children are centered by default.
  - Text elements and buttons: `padding`, `font-family`, `font-weight`, `line-height`, `letter-spacing`, `text-align`, `text-decoration`, and `white-space`. Text starts at the left edge, and button labels are centered. `color` and `font-size` are inherited. `color` also passes into child components, and slot contents take the color around the `<slot />`.
  - Inputs and lists: one `border` shared by all sides. Text inputs and lists also accept `padding`. The `background` of a slider is the color of its track. `::slider-thumb` accepts a background color, and `::slider-fill` the background of the part before the thumb, which can be a gradient over the whole track. `::checkmark` accepts the `color` of the mark of a checkbox, or of the thumb of a switch that is off.
- `:focus` accepts `outline-color` on inputs, lists and buttons and a background on inputs. `:hover` and `:active` on anything other than a button, a checkbox, a radio button or a list are errors. These states accept `background`, and on a button also `color`, `border-color` and `transform: scale()`. `:checked` on a checkbox or a radio button accepts `background`, `color` and `border-color`. `:disabled` also accepts `opacity`. Without such a rule, a disabled control is drawn at half opacity. `accent-color` sets the fill of a checked checkbox or radio button, the thumb of a slider and the highlighted row of a list. A disabled slider accepts `opacity` only. A rule that matches no element and a corner radius without a background produce Cargo warnings.
- A line break in template text, together with the indentation around it, becomes one space. Spacing within a line is preserved.
- `fused.map` starts with the input path. Each subsequent row holds four byte offsets: the start and end of a range in `fused.rs`, then the start and end in the component. Every token copied from the component has a row. A generated statement also has a row with an empty component range, which places code that the compiler wrote itself. The compiler reports its own errors at source locations, and the [CLI](#cli-and-hot-reload) translates rustc diagnostics through the map. The LSP does not use it yet.

The following design sections also describe features beyond this subset. For external scripts, evaluate a generated bindings contract that lets rust-analyzer handle ordinary Rust modules directly. For devices without the required GPU support, evaluate a software renderer behind the drawing API. Neither extension is implemented yet.

## Components and keyed lists

Run `cargo run -p fused-tasks` to try the [release checklist](examples/tasks/src/App.fused). Click **Toggle status** on one task and then **Reverse order**. The status follows the task key. **Remove** sends the selected task ID to the parent and drops that row and its subscriptions. **Show / hide** unmounts the entire list, so showing it again creates new row-local state.

The build script resolves a capitalized tag such as `<Task />` to a sibling `Task.fused` file. It tracks each reachable source once, rejects cyclic references, and emits separate Rust files and source maps. Each component resolves its own style rules. The generated Rust struct checks required prop names and types at build time.

| Child declaration | Parent syntax | Semantics |
| --- | --- | --- |
| `let title: String = prop();` | `title={task.1.to_owned()}` | Read-only reactive value |
| `let show: bool = binding();` | `bind:show={show}` | Shared writable signal |
| `let onreverse = event();` | `onreverse={reverse}` | Zero-argument callback |
| `let onremove: u32 = event();` | `onremove={remove}` | Invoke `onremove(task_id)` to pass a typed ID to the parent |
| `<slot />` | Children inside `<Controls>…</Controls>` | One required default slot built in the parent scope |

Use `{#if show}…{/if}` for a conditional subtree and `{#each tasks as task (task.0)}…{/each}` for a keyed vector. Each block accepts a single child. Use a div to group siblings. A block has no box of its own: the container around it lays out its contents with its own direction, gap, and alignment. In Rust, add `.contents()` to `Element::when`, `either`, or `keyed` for the same effect. Without it the group is a centered column that can have a size and a style. Keys must be unique and ordered. The key expression receives a reference to the item and returns an owned key. A duplicate key rejects that snapshot and emits a diagnostic. The latest valid snapshot stays in effect. Add `{:else}` before the closing tag to show another child when the condition is false or the list is empty. Named slots and optional prop defaults are still design targets.

Button handlers run inside `batch`. Reads see current signal values, and subscriptions run after the outermost batch finishes. Outside a batch, individual writes deliver notifications immediately. Structural watchers run in mount order before text subscriptions, so a removed parent retires its descendants before they read invalid state. A key removed and reintroduced in separate flushes gets a fresh instance even if both writes precede the next frame.

A default slot is a reusable factory. Its contents use the parent component’s bindings and styles, except for the inherited text color. Like a block, a slot has no box of its own. Run `cargo run -p fused-slot` to see the slot unmount and remount inside a condition.

The UI thread queues the latest list snapshot and reconciles it during layout or `Application::prepare` before drawing. Rust callers that drive a UI without the window host must invoke this method after structural changes. Reordering moves existing elements, updating row data writes into the retained row signal before other bindings run, and removal drops the subtree. The Rust API `Element::on_mount` runs at first placement and returns a cleanup callback that runs when the element drops.

## Handlers and background work

```svelte
<script>
    let items = state(Vec::<String>::new());
    let draft = state(String::new());

    fn init() {
        spawn(|| std::fs::read_to_string("items.txt")).then(move |result| {
            if let Ok(Ok(text)) = result {
                items = text.lines().map(str::to_owned).collect();
            }
        });
    }

    fn add() {
        if draft.trim().is_empty() { return; }
        items.push(draft.trim().to_owned());
        draft = String::new();
    }
</script>
```

The compiler rewrites each mention of state in a handler body.

- A read becomes `get()`, and `items = value` becomes `set(value)`. Assignments to a part, such as `items[0].done = true`, and compound assignments become `update`.
- Standard mutating methods such as `push`, `pop`, and `insert` run inside `update`. Other methods go through `Signal::guard`. A guard reads a snapshot, so a handler can write to a collection while it iterates over it. The first mutable call copies the value. If the same state is also written before that call finishes, the handler panics instead of losing a write. Split such an expression into two statements.
- A local variable with the same name shadows state until its block ends.
- State works inside `format!`, `println!`, `assert!`, `vec!`, `matches!`, and related standard macros, including inline `{name}` captures. Other macros receive the `Signal` itself.

A handler can call any other handler of the component by name, in any order of declaration: `fn remove(id: u32) { items.retain(|item| item.0 != id); save(); }`. Handlers that call each other in a cycle, including recursion, are an error. Use a loop or a Rust function instead. A button or `onsubmit` needs a handler without parameters.

`fn init()` runs once when the component is built. `spawn(work)` runs a closure on a new thread. `then` runs a callback on the UI thread with `Ok(value)`, or `Err(message)` if the work panicked. The callback runs inside `batch` and can write to state or start more work. Pass plain values such as `path.get()` to the thread, because signals cannot leave the UI thread.

`FolderDialog::new().title("Save to").directory(path).open()` shows the system dialog for choosing a folder. It returns a task like `spawn` does, and `then` receives `Ok(Some(path))`, or `Ok(None)` if the user cancelled. The window keeps drawing but ignores input until the dialog closes. Run `cargo run -p fused-settings` to try it together with [radio buttons](examples/settings/src/App.fused).

The crate in [tests/handlers](tests/handlers/src/App.fused) compiles and clicks through these cases.

## Keyboard, focus, and text input


Run `cargo run -p fused-todo` to try the [to-do list](examples/todo/src/App.fused).

Buttons and inputs receive focus in tree order with Tab and Shift+Tab, or with a click. Moving focus scrolls enclosing viewports to show the control. Enter and Space press a focused button, and Space toggles a checkbox. A group of radio buttons is one Tab stop, and the arrow keys choose the next or previous button in it. The arrow keys, Page Up, Page Down, Home, and End move a slider. The arrows change the option of a closed list, Enter, Space, or Alt+Down opens it, and Escape closes it. A focused control that becomes disabled ignores keys but keeps its place, so Tab continues from it. Buttons show a focus ring only after keyboard navigation, and inputs always show one. Rust code can read `Ui::focused` and call `Ui::set_focus`.

An input is one line of text. It supports caret movement by character and word, Home and End, selection with Shift, the mouse, or a double click, the plain-text clipboard, and IME composition. Pasted line breaks become spaces.

A text area keeps line breaks and stores them as `\n`. Up, Down, Home, and End follow the visible lines, Page Up and Page Down move by the height of the box, and Ctrl+Home and Ctrl+End go to the edges of the text. A triple click selects the text between two line breaks. Every edit scrolls the caret into view. The wheel scrolls the text without moving the caret, and passes on the rest of the distance at either end.

In both elements, edits write to the bound signal immediately, and any other write to the signal replaces the text and moves the caret to the end. Ctrl shortcuts use the key position when the active layout is not Latin. Ctrl+Z undoes a word, a run of deletions, or a paste at a time and restores the selection. Ctrl+Y or Ctrl+Shift+Z repeats it. The history ends when the application replaces the text. Steps older than the last 200, or beyond 4 MB of text, are dropped. Password fields are not implemented.

`run_with` takes `WindowOptions` with an icon, a minimum size, and a dark or light title bar. A handler can call `close_window()`, `hide_window()`, and `show_window()`. A hidden application keeps running and receives the results of `spawn`, so it can wait for another program and come back. Calling `hide_window()` in `init` opens the window hidden.

The window host converts winit events into `KeyEvent` and `ImeEvent`, so tests drive the same `Application::key` and `Application::ime` methods. `Ui::with_clipboard` replaces the system clipboard. `snapshot(&mut app, size, scale)` draws an application without a window and returns the pixels. While an input has focus, `Application::next_frame` schedules a redraw for the blinking caret. Otherwise the event loop sleeps until the next event.

### Input for embedded widgets

Build a widget with the public `Application` callbacks, then mount it with `Element::widget(view, size)`. The host delivers keyboard presses and repeats through `key` and releases through `key_up`. Both callbacks return whether a redraw is needed. The events use Fused types and do not depend on a specific window backend.

`KeyEvent::key` carries the logical key. Use `printable_text()` for typed text and `shortcut_char()` for character shortcuts. The shortcut helper uses the physical ASCII key position for non-Latin layouts. `Modifiers` exposes the raw Ctrl, Alt, Shift, and Super states as well as the platform's command and word-navigation modifiers. IME composition and commit arrive separately through `ime`.

The focused widget receives Tab so editors can indent and terminals can complete commands. Ctrl+Tab cycles focus, and Ctrl+Shift+Tab cycles it in reverse. `SystemClipboard`, `TextFace` and `Typesetter` are available through the Fused prelude.

## Design principles

| Inspiration | What Fused adopts |
| --- | --- |
| Svelte | Single-file components and compiled templates |
| SolidJS | Fine-grained dependencies between computations and individual nodes |
| Tauri | A straightforward workflow for running and building desktop apps with Rust logic |
| Flutter | A dedicated cross-platform rendering engine |

- A single engine powers both `.fused` components and plain Rust interfaces. Every template feature should also be available through the Rust API.
- Release builds compile templates into Rust ahead of time. The runtime manages the element tree, state, and bindings without parsing source markup at startup.
- Fused supports a documented subset of HTML and CSS. Full browser compatibility is outside the scope of the project.
- Rust extensions inside `<script>` are limited to component-specific features. Regular `.rs` modules use standard Rust.

## A counter from source to screen

### `src/App.fused`

```svelte
<script>
    let count = state(0);

    fn increment() {
        count += 1;
    }
</script>

<div class="container">
    <h1>Hello, Fused!</h1>
    <p>Clicks: {count}</p>

    <button onclick={increment}>Increment</button>

    {#if count > 10}
        <span>More than ten clicks!</span>
    {/if}
</div>

<style>
    .container {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 16px;
        height: 100%;
        background: #18181b;
        color: white;
    }

    button {
        padding: 12px 24px;
        background: #8b5cf6;
        border-radius: 8px;
        cursor: pointer;
        transition: background 150ms;
    }

    button:hover {
        background: #7c3aed;
    }
</style>
```

### `src/main.rs`

```rust
use fused::prelude::*;

include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() {
    Fused::new()
        .title("My App")
        .size(800, 600)
        .run(App);
}
```

The compiler generates Rust code for `App`. Each instance gets its own counter. The generated code creates the nodes, registers the handler, and binds the text and condition to the counter. Going from 10 to 11 updates the text and inserts a `span`. Going from 11 to 12 leaves the condition true, so the existing `span` stays in place.

## Three ways to build a UI

**Single-file components** keep logic, markup, and local styles together. The root component can import other components.

```text
src/
├── main.rs
├── App.fused
└── components/
    ├── Button.fused
    ├── Sidebar.fused
    └── Header.fused
```

**Separate files** let developers keep logic and styles alongside the template. The compiler resolves `src` paths relative to the component file.

```text
src/components/Counter/
├── Counter.fused
├── Counter.rs
└── Counter.css
```

```svelte
<script src="./Counter.rs" />

<div class="counter">
    <button onclick={increment}>{count}</button>
</div>

<style src="./Counter.css" />
```

We still need to define how an external Rust module exposes state and handlers to the template. External styles remain scoped to the component by default.

**Plain Rust** lets developers build widgets, libraries, and tests independently of the template compiler.

```rust
fn greeting() -> Element {
    column()
        .gap(16)
        .child(text("Hello, Fused!"))
        .child(button("Click me"))
}
```

## Compiler and runtime responsibilities

```text
Build time
  .fused + referenced .rs and .css files
      ↓
  fused-compiler
      parse sections → AST → analysis → intermediate representation (IR)
      ↓
  generate Rust in OUT_DIR → rustc → application

Runtime
  system events → handlers → state changes
                                  ↓
  fused-core                     update bindings
                                  ↓
  element tree → styles → layout → drawing commands
                                         ↓
  renderer → GPU → native window
```

### Component compilation

1. Discover input files and referenced resources. Record file names and source ranges for diagnostics.
2. Separate the script, template, and styles. A custom template lexer and parser build an abstract syntax tree (AST) from elements, attributes, expressions, and control flow blocks.
3. Parse Rust fragments with `syn` and styles with `lightningcss`. Handle Fused declarations separately from standard Rust syntax.
4. Resolve component names, identify static data, dynamic bindings, and event handlers, and determine style scopes. Leave Rust expression type checking to `rustc`.
5. Build an IR that describes node creation, property assignment, subscriptions, and branch management. Map each operation back to its source range.
6. Use `quote` and `proc-macro2` to generate Rust code that calls the runtime API through the public `fused` facade.

A custom template grammar gives us control over directives, attribute shorthand, and embedded Rust expressions. `html5ever` follows HTML5 parsing rules, while [rstml](https://docs.rs/rstml/) consumes Rust token streams. The parser also needs to preserve precise error locations in the original `.fused` file.

### Cargo integration

Initially, applications will use `fused` as a regular dependency and `fused-compiler` as a build dependency. A minimal `build.rs` looks like this.

```rust
fn main() {
    fused_compiler::compile("src/App.fused").unwrap();
}
```

The compiler writes the entry module `fused.rs` and generated files to [OUT_DIR](https://doc.rust-lang.org/cargo/reference/build-scripts.html). It emits `cargo::rerun-if-changed` directives for input files and directories so Cargo can detect added or removed components and changes to external scripts and styles.

This approach makes the generated Rust easy to inspect and lets developer tools reuse the parser. A future `component!("App.fused")` procedural macro could use the same compiler. Syntax highlighting and diagnostics inside `.fused` files will require editor integration.

## Reactivity and lifetimes

The compiler knows **where to write** an expression’s result. At runtime, signals track **which values** the expression read during its last evaluation. This avoids a virtual DOM and tree comparisons on each update.

```svelte
<script>
    let count = state(0);
    let doubled = derived(count * 2);

    fn increment() {
        count += 1;
    }
</script>

<h1>{count}</h1>
<p>{doubled}</p>
<button onclick={increment}>+1</button>
```

The following Rust sketch uses cloned handles to share a single signal.

```rust
let count = Signal::new(0);
let source = count.clone();
let doubled = Memo::new(move || source.get() * 2);

let target = count.clone();
let increment = move || {
    target.update(|value| *value += 1);
};
```

```text
count ──┬──→ h1 text
        └──→ doubled ──→ p text
```

Each instance creates its static nodes once. A signal change triggers dependent computations and updates the affected properties. A change in text width may also affect the layout of parents and siblings. A targeted binding update can therefore require repainting several elements.

Each component instance and dynamic branch owns its subscriptions and handlers. The runtime releases those resources when it removes the branch or instance. An expression can acquire a different set of dependencies each time it runs.

### Limits of syntax extensions

Inside `<script>`, the compiler can recognize `state` and `derived` declarations, simple assignments, and handlers that access instance state. A nested Rust `fn` cannot capture local variables, so a handler that references `count` needs to become a closure or method.

Mutable borrows, method calls, and well-known macros follow the rules in [Handlers and background work](#handlers-and-background-work). Asynchronous handlers and custom macros still need an explicit design.

## Components and templates

Component properties (props) and events are typed. This `Button.fused` example shows the proposed syntax for required props and default values.

```svelte
<script>
    pub let label: String;
    pub let disabled: bool = false;
    pub let onclick: Callback<()>;
</script>

<button {disabled} {onclick}>{label}</button>

<style>
    button {
        background: #6366f1;
        color: white;
        border-radius: 8px;
        padding: 10px 20px;
    }

    button:disabled {
        opacity: 0.5;
    }
</style>
```

This example in `App.fused` assumes the compiler exports the button through the `components` module.

```svelte
<script>
    use crate::components::Button;

    fn save() {
        println!("Saved!");
    }
</script>

<Button label="Save" onclick={save} />
```

Planned features include child content, named slots, two-way bindings, and lifecycle hooks. The examples below show the proposed syntax for conditionals, lists, and asynchronous states.

```svelte
{#if authenticated}
    <Profile user={user} />
{:else}
    <Login />
{/if}

{#each users as user}
    <UserCard {user} />
{/each}

{#await load_data()}
    <Spinner />
{:then data}
    <Content {data} />
{:catch error}
    <Error {error} />
{/await}
```

Lists need keys that preserve item state when the order changes. Asynchronous blocks need rules for handling component removal and stale results.

## Element tree, styles, and rendering

The runtime maintains a tree of live elements. Stable identifiers let bindings and handlers refer to individual nodes. A simplified node might look like this.

```rust
struct Node {
    id: NodeId,
    scope: ScopeId,
    kind: ElementKind,
    style: ComputedStyle,
    children: Vec<NodeId>,
}
```

**Styles.** [Lightning CSS](https://docs.rs/lightningcss/) parses CSS. The Fused style engine matches selectors, resolves the cascade and specificity, and handles inheritance and variables. A component’s local rules apply only within its `ScopeId`, so the compiler can omit synthetic HTML attributes.

**Events.** The windowing layer forwards input to the runtime. The runtime uses layout bounds and clipping regions to identify the element under the pointer, updates `:hover`, `:active`, and `:focus` states, and calls event handlers. Keyboard navigation depends on focus management and tab order.

**Layout.** [Taffy](https://docs.rs/taffy/) receives layout properties and content measurements. The text layer measures lines based on available width and wrapping rules. Flexbox comes first, followed by Grid.

**Rendering.** The engine converts layout and computed styles into drawing commands for shapes, text, and images, respecting clipping and stacking order. A dedicated renderer interface keeps GPU backend types out of the public component API.

**Updates.** A color change usually requires only a repaint. Changing padding affects layout. Animations and transitions should run the affected stages on each frame while the value changes.

## Candidate libraries

| Responsibility | Candidates |
| --- | --- |
| Windows and system events | `winit` |
| GPU access and vector graphics | `wgpu`, `vello` |
| Flexbox and Grid | `taffy` |
| Text measurement and layout | `parley` |
| CSS parsing | `lightningcss` |
| Rust parsing and code generation | `syn`, `quote`, `proc-macro2` |
| Node storage | `slotmap` |
| Platform accessibility integration | `accesskit` |
| File watching | `notify` |
| Diagnostics | `miette` |

The first rendering integration test should verify how `winit`, `wgpu`, `vello`, `taffy`, and `parley` work together in a single window with text and a button.

## Workspace architecture

All twelve crates live under `crates/`. The root [Cargo.toml](Cargo.toml) owns shared metadata and internal dependency versions. Each package declares its direct dependencies explicitly. The table lists Cargo dependencies from consumer to provider.

| Crate | Responsibility | Direct workspace dependencies |
| --- | --- | --- |
| [`fused`](crates/fused/) | Public facade for the Fused GUI framework. | `fused-core`, `fused-reactive`, `fused-style` |
| [`fused-core`](crates/fused-core/) | Native window lifecycle, element tree, event dispatch, and layout coordination. | `fused-reactive`, `fused-style`, `fused-renderer` |
| [`fused-compiler`](crates/fused-compiler/) | Parsing, analysis, diagnostics, and Rust code generation for .fused components. | `fused-style` |
| [`fused-reactive`](crates/fused-reactive/) | Signals, derived values, subscriptions, and reactive lifetimes. | None |
| [`fused-style`](crates/fused-style/) | CSS parsing, scoped selectors, cascade, and computed styles. | None |
| [`fused-renderer`](crates/fused-renderer/) | Drawing commands, text rendering, clipping, and GPU backends. | None |
| [`fused-macros`](crates/fused-macros/) | Procedural macros for compiling Fused components. | `fused-compiler` |
| [`fused-router`](crates/fused-router/) | Navigation, route matching, and reactive route state. | `fused-reactive` |
| [`fused-ui`](crates/fused-ui/) | Reusable widgets built on the public Fused API. | `fused` |
| [`fused-cli`](crates/fused-cli/) | Project creation, development, and build commands for Fused. | None |
| [`fused-lsp`](crates/fused-lsp/) | Language server for .fused components. | `fused-compiler` |
| [`fused-devtools`](crates/fused-devtools/) | Runtime inspection and debugging tools for Fused applications. | `fused-core` |

### Dependency boundaries

- **Runtime.** Applications depend on `fused`. The facade exposes the supported application API. The core coordinates the tree, input, and layout and translates computed styles into renderer commands. The renderer has no knowledge of the component tree. Keep GPU types behind the renderer boundary.
- **Build tools.** The compiler generates references to the facade without linking the runtime. The procedural macro and language server reuse the compiler. The CLI drives Cargo and reads the source maps. They stay outside the default application dependency graph.
- **Shared styles.** The compiler and core share style types. When CSS parsing is implemented, gate parser dependencies behind a feature enabled by the compiler so release applications can use computed styles independently.
- **Extensions.** Widgets consume the same facade as applications. Routing depends only on reactive state. DevTools can inspect core data through an explicit inspection API. Core must remain independent of these extensions.
- **Delivery.** The CLI package targets the `fused` executable, and the language server targets `fused-lsp`. The language server currently reports that it is unavailable and exits with failure. Version `0.0.1` packages are early placeholders without usable framework APIs. Before releasing dependent crates, review their public APIs, package contents, and dependency versions, then publish dependencies first.

### Engineering standards

Develop each feature in its owning crate from the start. Keep implementation details private and expose only the contracts required by consumers. Cover behavior with unit tests in the owning crate and integration tests at crate boundaries. Use the counter and task list as end-to-end checks of the production code paths.

Run the following checks from the workspace root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

## Developer tools

### Diagnostics

Errors should point to the original component. Passing a string to a boolean prop should produce a diagnostic like this.

```text
error[F0021]: incompatible property type
  --> src/App.fused:12:18
   |
12 | <Button disabled="hello" />
   |                  ^^^^^^^ expected bool, found string
   |
   = help: use disabled={true}
```

The parser and analyzer can report errors directly using stored source ranges. The CLI maps diagnostics from `rustc` back to the original expressions. Error codes of its own, such as `F0021`, are still a design target.

### CLI and hot reload

```sh
cargo install --git https://github.com/phphackerr/fused fused-cli
fused new my-app
cd my-app
fused dev
fused build --release
```

Cargo builds the `fused` executable and places it in its `bin` directory, which rustup adds to `PATH`. In a checkout, use `cargo install --path crates/fused-cli --locked`.

- `fused new` runs `cargo new` and adds a component, a build script, and the dependencies. They come from GitHub until usable crates are published. `--path <checkout>` uses a local copy.
- `fused dev` builds the application and opens its window. It polls the sources of local packages and the other inputs reported by Cargo, such as included files. After a change it builds again and restarts the application, so state held in memory is lost. The old window stays open while the build runs and if it fails. Closing the window after a successful build ends the command. The application runs from a copy named `<name>.dev`, because Windows locks a running executable.
- In a workspace with several applications, choose one with `-p`. Arguments after `--` go to the application.
- `fused build` builds once and prints the path of the executable.

Both build commands show errors and warnings from rustc and from the Fused compiler at their position in the `.fused` file. Messages about ordinary Rust files are unchanged.

Updating a running application without a restart is the next step. The target behavior is as follows.

| Change | Expected behavior in development |
| --- | --- |
| CSS | Update rules and recompute affected styles |
| Static text | Update the text node and recalculate layout if needed |
| Template structure | Rebuild the affected component if its bindings remain compatible |
| Rust logic or new expressions | Trigger incremental recompilation |

A shared IR lets release builds generate Rust and development builds apply compatible changes dynamically. New Rust code still requires compilation. The same representation could eventually support a UI inspector and a visual editor.

## Development roadmap

| Milestone | Scope | Acceptance criteria |
| --- | --- | --- |
| 1. Native window | GPU rendering, rectangles, rounded corners, text, Flexbox, and pointer input | A visible button responds to the pointer and stays aligned as the window resizes |
| 2. Runtime | Element tree, events, signals, derived values, and targeted updates | A plain Rust counter updates its text without recreating static nodes |
| 3. Compiler | `.fused` parsing, AST, Rust expressions, basic CSS, IR, and code generation | Cargo builds the same counter from a `.fused` file |
| 4. Components | Props, events, slots, conditionals, loops, two-way bindings, and lifecycle hooks | A task list preserves item state when reordered and releases subscriptions when items are removed |
| 5. Developer tools | CLI, hot reload, VS Code, LSP, formatter, and DevTools | A developer can create a project, edit styles while the app runs, and see errors in the source file |

The first end-to-end goal is identical behavior for the plain Rust and `.fused` counters. Comparing them will test the boundary between the compiler and runtime before we expand the language.
