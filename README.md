# Fused

Fused compiles single-file UI components into native Rust. The window runs on winit, Taffy computes layout, Parley shapes text, and Vello renders through wgpu. The application runs without a browser or JavaScript engine.

**Development status.** Build from this repository. The published 0.0.1 crates are placeholders. The component syntax and Rust API can change.

## Try it

Use a recent stable Rust toolchain with Cargo and a desktop session with a wgpu adapter that supports Vello compute shaders. From the repository root, run one example at a time.

| Command | What to try |
| --- | --- |
| `cargo run -p fused-reader` | Resize the window, scroll through the article, and expand the harbour note. |
| `cargo run -p fused-counter` | Click Increment and watch the derived value change. |
| `cargo run -p fused-tasks` | Toggle a task, reverse the list, then remove another task. The checked state follows the task ID. |
| `cargo run -p fused-todo` | Type a task and press Enter, then use Tab and Space to check it off or remove it without the mouse. |
| `cargo run -p fused-slot` | Hide and reopen a panel containing parent-supplied content. |
| `cargo run -p fused --example native` | Compare the counter with its plain Rust implementation. |

## Create a project

```sh
cargo install --git https://github.com/phphackerr/fused fused-cli
fused new my-app
cd my-app
fused dev
```

Cargo installs the `fused` command into its `bin` directory, which rustup normally adds to `PATH`. From a local checkout, run `cargo install --path crates/fused-cli --locked` and pass the checkout to `fused new my-app --path <checkout>`.

`fused dev` opens the window, then rebuilds and restarts it whenever a file changes. Errors point to the line in the `.fused` file. The first build takes a few minutes. Use `fused build --release` for the final executable.

## Write a component

```svelte
<script>
    let count = state(0_u64);
    fn increment() {
        count += 1;
    }
</script>

<div>
    <p>Clicks: {count}</p>
    <button onclick={increment}>Increment</button>
</div>

<style>
    div { gap: 12px; padding: 16px; }
    button { background: #227360; color: white; height: 40px; border-radius: 8px; }
</style>
```

Start with the [counter source](examples/counter/src/App.fused). Its [build script](examples/counter/build.rs) compiles the component and its styles before Rust builds the application. The [task list](examples/tasks/src/App.fused) adds typed props, events, slots, two-way bindings, and keyed rows.

The [reader example](examples/reader/src/App.fused) uses an image, automatic text measurement, wrapping, percentage dimensions, a scrollable panel, and a text area. Width and height accept `auto`, pixels, or percentages. The [to-do list](examples/todo/src/App.fused) binds an input to a string and saves tasks to `tasks.txt` in the background. Set `FUSED_TODO_FILE` to use another file. See the [architecture and supported syntax](ARCHITECTURE.md) for implementation details and planned features.

## Check a change

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-targets --all-features --locked
```

The automated tests exercise generated components and input without opening a window.

## License

Choose either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
